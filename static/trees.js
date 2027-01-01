// WorldForge — trees, bushes, stones & grass standing on the ground.
// Loaded after app.js & render.js, whose state, camera & helpers it uses, and after treegen.js, which grows the plants.
// The server says what grows where (see crates/world-render/src/flora.rs).
//
// Every species has many individuals, grown in workers as they come into view. All of them live in one texture of
// numbers, from which the shaders build wood & twigs: a single call draws the trees of all species at the same distance.
// The farther, the fewer & larger the twigs. Close to the eye, each twig is made of real leaves; its picture is taken
// from these very leaves. From afar, trees are drawn from pictures taken all around, lit like the others.

const SCATTER_BYTES = 16;
const KIND_COUNT = 40;
const FIRST_STONE = 35;
const GRASS = 38;
const FLOWER = 39;
// Heights are drawn a little too tall.
const TALL = 1.18;

function randomFrom(seed) {
  let a = (seed * 2654435761) >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
const mix = (a, b, t) => a + (b - a) * t;
const clamp01 = (x) => Math.max(0, Math.min(1, x));
const linear = (c) => c.map((v) => (v /= 255) && (v < 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));

// Shaders are all sent to the compiler before any is needed: it works on several at once. `compiled` waits for them.
const compiling = [];
function compile(vs, fs, names) {
  const program = gl.createProgram(), shaders = [[gl.VERTEX_SHADER, vs], [gl.FRAGMENT_SHADER, fs]].map(([type, source]) => {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
    return shader;
  });
  gl.linkProgram(program);
  const made = { program, loc: {} };
  compiling.push({ made, shaders, names });
  return made;
}
function compiled() {
  for (const { made, shaders, names } of compiling.splice(0)) {
    if (!gl.getProgramParameter(made.program, gl.LINK_STATUS)) throw new Error(shaders.map((s) => gl.getShaderInfoLog(s)).join("\n") + gl.getProgramInfoLog(made.program));
    for (const n of names) made.loc[n] = gl.getUniformLocation(made.program, n);
  }
}

// ---------------- Pictures of leaves & bark, painted once ----------------
// One layer for each. `color` holds the color & what the picture covers, `shape` the slope of the surface (x, y)
// and how much light gets through (leaves) or into the cracks (bark). Pictures of plants use the same two.

// ---------------- Pictures of leaves & bark ----------------
// `color` holds the color & what the picture covers, `shape` the slope of the surface (x, y) and how much light gets
// through (leaves) or into the cracks (bark). Pictures of plants use the same two.
const LEAF_PX = QUALITY === 2 ? 512 : 256;
const NO_PICTURE = 255; // stones

// Strokes of a picture of leaves, from the back to the front
const STROKE = 16;
const [LEAF, NEEDLE, TWIG, BLADE, PALM] = [0, 1, 2, 3, 4];
class Spray {
  constructor(color, rnd) {
    this.rnd = rnd;
    this.color = linear(color);
    this.strokes = [];
    this.tile = null; // quarter of the picture to draw in, or all of it
    this.stretch = 1; // how many times wider than life: narrow shoots fill the width of their picture
  }
  stroke(z, x, y, angle, len, half, { shape = LEAF, lobes = 0, deep = 0, bend = 0, thin = 0.8, tilt = 0.5, color = null } = {}) {
    const { rnd } = this, t = rnd();
    // Those at the back get less light; young leaves are lighter & more yellow.
    const deepness = shape === TWIG ? 1 : 0.55 + 0.5 * clamp01(z);
    const c = color || this.color.map((v, k) => v * (0.72 + 0.56 * t) * mix(1, [1.10, 1.03, 0.82][k], t * t));
    if (this.stretch !== 1) {
      const across = Math.sin(angle) * this.stretch, along = Math.cos(angle), longer = Math.hypot(across, along);
      [x, angle, len, half] = [0.5 + (x - 0.5) * this.stretch, Math.atan2(across, along), len * longer, (half * this.stretch) / longer];
    }
    if (this.tile) [x, y, len, half] = [(this.tile[0] + x) / 2, (this.tile[1] + y) / 2, len / 2, half / 2];
    this.strokes.push([z, x, y, angle, len, half, shape, lobes, deep, ...c.map((v) => v * deepness), thin, (rnd() - 0.5) * 2 * tilt, (rnd() - 0.5) * 2 * tilt, bend, 0]);
  }
  twig(a, b, half, color = [0.075, 0.055, 0.038]) {
    const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
    this.stroke(0.4, a[0], a[1], Math.atan2(dx, dy), Math.hypot(dx, dy), half, { shape: TWIG, thin: 0, tilt: 0, color });
  }
  // A bent stem; returns its course
  stem(from, angle, len, bend, half, color) {
    const at = (t) => { const a = angle + bend * t * 0.5; return [from[0] + Math.sin(a) * len * t, from[1] + Math.cos(a) * len * t, angle + bend * t]; };
    for (let k = 0; k < 5; k++) this.twig(at(k / 5), at((k + 1) / 5), half * (1 - 0.13 * k), color);
    return at;
  }
  needles(x, y, angle, count, len, spread, half = 0.0016, color = null) {
    for (let i = 0; i < count; i++) this.stroke(this.rnd(), x, y, angle + (this.rnd() - 0.5) * 2 * spread, len * (0.7 + 0.5 * this.rnd()), half, { shape: NEEDLE, thin: 0.25, bend: (this.rnd() - 0.5) * 0.2, color });
  }
}

// What a twig is made of: its leaves, or shoots bristling with needles. Each picture holds four of them, stalk downwards.
const single = (half, style = {}) => (s, k) => s.stroke(1, 0.5, 0.03, 0, 0.94, half * (0.92 + 0.16 * s.rnd()), { tilt: 0.15, bend: (s.rnd() - 0.5) * 0.12, ...style });
// A shoot & its needles, `reach` long (in lengths of the shoot), laid out as widely as the picture
const needled = ({ many = 34, reach = 0.14, spread = 0.9, half = 0.008, stem = [0.13, 0.095, 0.055], thick = 0.010, tip = 6, wide = 0.14 }) => Object.assign((s, k) => {
  s.stretch = 0.5 / wide;
  const at = s.stem([0.5, 0.0], 0, 0.95 - 0.6 * reach, (k - 1.5) * 0.03, thick, stem);
  for (let i = 0; i < many; i++) {
    const t = (i + s.rnd()) / many, [x, y, a] = at(t), long = reach * (0.75 + 0.35 * Math.sin(Math.PI * Math.min(1, 0.25 + t * 0.85)));
    for (const side of [1, -1]) s.needles(x, y, a + side * spread * (0.70 + 0.45 * s.rnd()), 1, long, 0.10, half);
    if (i % 3 === 0) s.needles(x, y, a, 1, long * 0.8, 0.5, half);
  }
  s.needles(...at(1), tip, reach * 0.85, 0.7, half);
}, { narrow: wide });
// Leaves made of several: like the fingers of a hand, or in two rows
const fingers = (many, half) => (s) => { for (let i = 0; i < many; i++) { const a = (i / (many - 1) - 0.5) * 3.7; s.stroke(1 - Math.abs(a) * 0.1, 0.5, 0.40, a, (0.56 - 0.10 * Math.abs(a) * 0.6) * (0.9 + 0.15 * s.rnd()), half, { tilt: 0.45 }); } s.twig([0.5, 0], [0.5, 0.41], 0.010, [0.10, 0.12, 0.045]); };
const feather = (s, k) => { for (let i = 0; i < 9; i++) { const y = 0.12 + 0.088 * i; for (const side of [1, -1]) { const l = 0.42 * Math.sin(Math.PI * Math.min(1, 0.25 + 0.75 * y)), at = s.stem([0.5, y], side * (1.05 - 0.25 * y), l, -side * 0.2, 0.006, [0.10, 0.12, 0.05]); for (let j = 1; j < 11; j++) for (const w of [1, -1]) { const [x, v, a] = at(j / 11); s.stroke(s.rnd(), x, v, a + w * 1.15, 0.062, 0.013, { tilt: 0.3 }); } } } s.twig([0.5, 0], [0.5, 0.95], 0.008, [0.10, 0.12, 0.05]); };

// Colors as measured on real leaves (in sRGB). pale: how much lighter & grayer the lower side is; thin: how much light
// gets through; gloss: wax. `blade` paints what the twig is made of, `twig` lays it out, see TWIGS.
const FOLIAGE = {
  oak: { color: [79, 97, 60], pale: 0.35, thin: 0.9, gloss: 0.35, blade: single(0.29, { lobes: 4.0, deep: 0.42 }), twig: (t) => t.spray({ size: 0.142, wide: 0.62, sides: 9, gap: 0.52, tuft: 4 }) },
  beech: { color: [82, 104, 59], pale: 0.25, thin: 1.1, gloss: 0.30, blade: single(0.31), twig: (t) => t.spray({ size: 0.105, wide: 0.66, sides: 10, gap: 0.62, open: 0.85, level: 0.75 }) },
  maple: { color: [86, 106, 63], pale: 0.55, thin: 1.0, gloss: 0.25, blade: single(0.47, { shape: PALM }), twig: (t) => t.spray({ size: 0.165, wide: 1.0, sides: 9, gap: 0.72, pairs: true }) },
  birch: { color: [91, 110, 66], pale: 0.25, thin: 1.1, gloss: 0.30, blade: single(0.37, { lobes: 0, deep: 0 }), twig: (t) => t.spray({ size: 0.101, wide: 0.78, sides: 9, gap: 0.76, hang: 0.5 }) },
  poplar: { color: [88, 108, 65], pale: 0.45, thin: 1.0, gloss: 0.45, blade: single(0.42), twig: (t) => t.spray({ size: 0.123, wide: 0.90, sides: 8, gap: 0.67 }) },
  willow: { hangs: true, color: [109, 123, 84], pale: 0.70, thin: 0.9, gloss: 0.30, blade: single(0.085), twig: (t) => t.strand({ size: 0.165, wide: 0.18 }) },
  olive: { color: [102, 110, 86], pale: 1.4, thin: 0.35, gloss: 0.45, blade: single(0.13), twig: (t) => t.spray({ size: 0.149, wide: 0.27, sides: 9, gap: 0.37, pairs: true }) },
  holm: { color: [63, 75, 50], pale: 0.90, thin: 0.35, gloss: 0.70, blade: single(0.24), twig: (t) => t.spray({ size: 0.116, wide: 0.52, sides: 9, gap: 0.49 }) },
  laurel: { color: [64, 84, 50], pale: 0.45, thin: 0.5, gloss: 0.90, blade: single(0.21), twig: (t) => t.spray({ size: 0.204, wide: 0.44, sides: 7, gap: 0.34, tuft: 5 }) },
  acacia: { color: [96, 109, 72], pale: 0.15, thin: 0.8, gloss: 0.15, blade: feather, twig: (t) => t.spray({ size: 0.150, wide: 0.80, sides: 7, gap: 0.82, level: 0.6 }) },
  baobab: { color: [87, 106, 65], pale: 0.3, thin: 0.9, gloss: 0.4, blade: fingers(6, 0.085), twig: (t) => t.spray({ size: 0.253, wide: 1.0, sides: 6, gap: 0.67, tuft: 4 }) },
  teak: { color: [92, 109, 67], pale: 0.45, thin: 0.75, gloss: 0.25, blade: single(0.33), twig: (t) => t.spray({ size: 0.297, wide: 0.68, sides: 5, gap: 0.46, pairs: true }) },
  kapok: { color: [84, 104, 63], pale: 0.25, thin: 0.9, gloss: 0.4, blade: fingers(7, 0.070), twig: (t) => t.spray({ size: 0.165, wide: 1.0, sides: 9, gap: 0.61 }) },
  dipterocarp: { color: [72, 90, 55], pale: 0.4, thin: 0.6, gloss: 0.7, blade: single(0.25), twig: (t) => t.spray({ size: 0.138, wide: 0.52, sides: 9, gap: 0.46, tuft: 4 }) },
  fig: { color: [68, 88, 53], pale: 0.3, thin: 0.5, gloss: 0.9, blade: single(0.27), twig: (t) => t.spray({ size: 0.165, wide: 0.56, sides: 8, gap: 0.49, tuft: 4 }) },
  mangrove: { color: [74, 92, 55], pale: 0.35, thin: 0.45, gloss: 0.9, blade: single(0.25), twig: (t) => t.spray({ size: 0.187, wide: 0.52, sides: 7, gap: 0.44, pairs: true, tuft: 5 }) },
  bamboo: { color: [104, 120, 71], pale: 0.3, thin: 1.0, gloss: 0.3, blade: single(0.075, { shape: BLADE }), twig: (t) => t.spray({ size: 0.264, wide: 0.16, sides: 7, gap: 0.24, hang: 0.9, tuft: 5 }) },
  spruce: { color: [81, 98, 66], pale: 0.1, thin: 0.25, gloss: 0.25, blade: needled({ many: 30, reach: 0.15, spread: 0.85, half: 0.0095, wide: 0.135 }), twig: (t) => t.bough({ sides: 19, open: 0.92, len: 0.47, piece: 0.165, wide: 0.150, level: 0.45, loose: 0.22 }) },
  fir: { color: [78, 98, 68], pale: 0.35, thin: 0.25, gloss: 0.45, blade: needled({ many: 25, reach: 0.17, spread: 1.20, half: 0.011, wide: 0.165 }), twig: (t) => t.bough({ sides: 18, open: 1.0, len: 0.48, piece: 0.150, wide: 0.175, level: 0.85, loose: 0.10 }) },
  redwood: { color: [72, 88, 58], pale: 0.2, thin: 0.3, gloss: 0.3, blade: needled({ many: 24, reach: 0.17, spread: 1.15, half: 0.012, wide: 0.165 }), twig: (t) => t.bough({ sides: 16, open: 0.9, len: 0.44, piece: 0.135, wide: 0.165, level: 0.6, loose: 0.3 }) },
  larch: { color: [101, 113, 77], pale: 0.1, thin: 0.7, gloss: 0.10, blade: Object.assign((s) => { s.stretch = 0.5 / 0.19; for (let j = 0; j < 7; j++) { const y = 0.06 + 0.135 * j, x = 0.5 + (j % 2 ? 0.012 : -0.012); for (let i = 0; i < 17; i++) s.needles(x, y, (i / 17) * 6.283 + 0.3 * s.rnd(), 1, 0.15 * (0.7 + 0.4 * s.rnd()), 0.1, 0.0075); } s.twig([0.5, 0], [0.5, 0.94], 0.009, [0.17, 0.125, 0.075]); }, { narrow: 0.19 }), twig: (t) => t.bough({ sides: 13, open: 1.05, len: 0.42, piece: 0.21, wide: 0.19, loose: 0.7, level: 0.2 }) },
  pine: { color: [77, 91, 62], pale: 0.1, thin: 0.25, gloss: 0.35, blade: Object.assign((s) => { s.stretch = 0.5 / 0.34; for (let j = 0; j < 17; j++) { const y = 0.02 + 0.040 * j, wide = 1.20 - 0.045 * j; for (const side of [1, -1]) for (let i = 0; i < (j > 12 ? 3 : 1); i++) s.needles(0.5, y, side * wide * (0.35 + 0.75 * s.rnd()), 1, 0.38, 0.12, 0.0052); } s.twig([0.5, 0], [0.5, 0.62], 0.016, [0.16, 0.115, 0.07]); }, { narrow: 0.34 }), twig: (t) => t.tufts({ many: 13, size: 0.27 }) },
  cypress: { color: [70, 85, 57], pale: 0.1, thin: 0.2, gloss: 0.2, blade: Object.assign((s, k) => { s.stretch = 0.5 / 0.26; const at = s.stem([0.5, 0], 0, 0.86, (k - 1.5) * 0.08, 0.013, s.color.map((v) => v * 0.8)); for (let i = 0; i < 16; i++) { const t = 0.05 + (0.92 * i) / 16, [x, y, a] = at(t), side = i % 2 ? 1 : -1, l = 0.30 * (1 - 0.65 * t) * (0.7 + 0.5 * s.rnd()), b = s.stem([x, y], a + side * (0.55 + 0.25 * s.rnd()), l, -side * 0.3, 0.011, s.color.map((v) => v * (0.75 + 0.5 * s.rnd()))); for (let j = 1; j < 4; j++) { const [u, v, c] = b(j / 4); s.needles(u, v, c + (j % 2 ? 0.5 : -0.5), 1, l * 0.42, 0.2, 0.012); } } s.needles(...at(1), 3, 0.10, 0.4, 0.012); }, { narrow: 0.26 }), twig: (t) => t.bough({ sides: 15, open: 0.55, len: 0.42, piece: 0.22, wide: 0.26, loose: 0.45, level: 0.2 }) },
  saxaul: { color: [111, 118, 93], pale: 0.1, thin: 0.4, gloss: 0.1, blade: (s) => { for (let i = 0; i < 16; i++) s.stem([0.5, 0.05 + 0.03 * i], (s.rnd() - 0.5) * 1.2, 0.45 + 0.25 * s.rnd(), (s.rnd() - 0.5) * 0.4, 0.011, s.color.map((v) => v * (0.7 + 0.6 * s.rnd()))); }, twig: (t) => t.bough({ sides: 10, open: 0.7, len: 0.40, piece: 0.26, wide: 0.70, loose: 0.8 }) },
  palm: { long: true, color: [89, 106, 63], pale: 0.2, thin: 0.6, gloss: 0.6, blade: single(0.045, { shape: BLADE }), twig: (t, k) => t.frond(k, { many: 13, wide: 0.050, drop: 0.45, open: 0.95 }) },
  datepalm: { long: true, color: [102, 114, 88], pale: 0.2, thin: 0.35, gloss: 0.4, blade: single(0.045, { shape: BLADE }), twig: (t, k) => t.frond(k, { many: 13, wide: 0.044, drop: 0.15, open: 0.72 }) },
  treefern: { long: true, color: [82, 104, 59], pale: 0.35, thin: 1.0, gloss: 0.15, blade: (s) => { for (let j = 0; j < 20; j++) for (const w of [1, -1]) s.stroke(s.rnd(), 0.5, 0.03 + 0.046 * j, w * 1.15, 0.155 * (1 - (j / 20) ** 2 * 0.9), 0.024, { tilt: 0.3, bend: -w * 0.2 }); s.twig([0.5, 0], [0.5, 0.95], 0.012, [0.09, 0.12, 0.04]); }, twig: (t, k) => t.frond(k, { many: 11, wide: 0.115, drop: 0.35, open: 1.20 }) },
  yucca: { color: [99, 106, 84], pale: 0.1, thin: 0.15, gloss: 0.3, blade: single(0.05, { shape: BLADE }), twig: (t) => t.rosette({ many: 40 }) },
  bush: { color: [82, 97, 62], pale: 0.35, thin: 0.9, gloss: 0.3, blade: single(0.30), twig: (t) => t.spray({ size: 0.165, wide: 0.62, sides: 8, gap: 0.55 }) },
  heath: { color: [88, 91, 65], pale: 0.1, thin: 0.3, gloss: 0.1, blade: (s, k) => { const at = s.stem([0.5, 0], 0, 0.94, 0.1, 0.014, [0.11, 0.075, 0.045]); for (let j = 2; j < 26; j++) s.needles(...at(j / 26), 4, 0.13, 1.1, 0.013); if (k < 2) for (let j = 0; j < 11; j++) { const [x, y] = at(0.45 + 0.05 * j); s.stroke(1, x + 0.06 * (s.rnd() - 0.5), y, s.rnd() * 6, 0.10, 0.030, { color: k ? [0.26, 0.12, 0.19] : [0.33, 0.19, 0.26] }); } }, twig: (t) => t.bough({ sides: 9, open: 0.55, len: 0.48, piece: 0.34, wide: 0.42, loose: 0.7 }) },
  sage: { color: [130, 133, 115], pale: 0.15, thin: 0.4, gloss: 0.1, blade: single(0.20), twig: (t) => t.spray({ size: 0.143, wide: 0.42, sides: 10, gap: 0.44 }) },
  fern: { long: true, color: [84, 104, 60], pale: 0.35, thin: 1.0, gloss: 0.15, blade: (s) => { for (let j = 0; j < 20; j++) for (const w of [1, -1]) s.stroke(s.rnd(), 0.5, 0.03 + 0.046 * j, w * 1.15, 0.155 * (1 - (j / 20) ** 2 * 0.9), 0.024, { tilt: 0.3, bend: -w * 0.2 }); s.twig([0.5, 0], [0.5, 0.95], 0.012, [0.09, 0.12, 0.04]); }, twig: (t, k) => t.frond(k, { many: 11, wide: 0.105, drop: 0.25, open: 1.20 }) },
};
const LEAVES = Object.keys(FOLIAGE), leafOf = Object.fromEntries(LEAVES.map((name, i) => [name, i]));

// Twigs, 1 long & wide, laid out in depth: { at, up, face } of each leaf, its length & half-width, which of the four
// pictures it wears, and stems. All the leaves of a twig are drawn close to the eye; their picture stands for them farther.
const MOST_PARTS = 170;
class Twig {
  constructor(rnd) {
    this.rnd = rnd;
    this.parts = [];
    this.narrow = 0; // 8 for shoots with needles, whose pictures are stretched sideways
  }
  // Brings all of it within the picture, but for fronds, which go on from one picture to the next.
  fit() {
    let [left, right, low, high] = [0.1, 0.1, 0, 0.5];
    for (const { at, up, face, len, half } of this.parts) {
      const side = v3Cross(up, face);
      for (const [t, w] of [[0, 0], [0.45, 0.8], [0.45, -0.8], [1, 0]]) {
        const x = at[0] + up[0] * len * t + side[0] * half * w, y = at[1] + up[1] * len * t + side[1] * half * w;
        [left, right, low, high] = [Math.max(left, -x), Math.max(right, x), Math.min(low, y), Math.max(high, y)];
      }
    }
    const k = Math.min(0.484 / Math.max(left, right), 0.972 / (high - low));
    for (const p of this.parts) { p.at = [p.at[0] * k, (p.at[1] - low) * k + 0.004, p.at[2] * k]; p.len *= k; p.half *= k; }
  }
  part(at, up, face, len, half, code, tone) { if (this.parts.length < MOST_PARTS) this.parts.push({ at, up: v3Norm(up), face: v3Norm(face), len, half, code, tone }); }
  // Of a leaf that grows at `angle` from the upward axis of the picture: `pitch` lifts its tip out of the picture, `roll` turns it around its vein.
  leaf(at, angle, len, half, { pitch = 0, roll = 0 } = {}) {
    const c = Math.cos(pitch), up = [Math.sin(angle) * c, Math.cos(angle) * c, Math.sin(pitch)], side = [Math.cos(angle), -Math.sin(angle), 0];
    const face = v3Cross(side, up), k = face[2] < 0 ? -1 : 1;
    this.part(at, up, v3Add(v3Scale(face, k * Math.cos(roll)), v3Scale(side, Math.sin(roll))), len, half, Math.floor(this.rnd() * 4) + this.narrow, this.rnd());
  }
  stem(from, angle, len, bend, half, rise = 0, pieces = 3) {
    const at = (t) => { const a = angle + bend * t * 0.5; return [from[0] + Math.sin(a) * len * t, from[1] + Math.cos(a) * len * t, from[2] + rise * len * t, angle + bend * t]; };
    for (let k = 0; k < pieces; k++) { const a = at(k / pieces).slice(0, 3), b = at((k + 1) / pieces).slice(0, 3), d = v3Sub(b, a); this.part(a, d, [0, 0, 1], Math.hypot(...d) * 1.04, half * (1 - (0.6 * k) / pieces), 4, 0.5); }
    return at;
  }
  // Leaves in turn (or by pairs) along a stem that parts, all within an oval
  spray({ size, wide, sides = 7, gap = 0.5, open = 0.95, level = 0.35, tuft = 2, pairs = false, hang = 0 }) {
    const { rnd } = this, wild = 1 - level, main = this.stem([0, 0, 0], 0, 0.80, (rnd() - 0.5) * 0.5, 0.0075, 0, 4);
    const leaves = (at, len, first) => {
      const n = Math.max(1, Math.round((len * (1 - first)) / (size * gap * (pairs ? 1.7 : 1))));
      for (let k = 0; k < n; k++) {
        const [x, y, z, a] = at(first + ((1 - first) * (k + 0.3 * rnd())) / n);
        for (const side of pairs ? [1, -1] : [k % 2 ? 1 : -1]) this.leaf([x, y, z], a + side * open * (0.7 + 0.6 * rnd()) + hang * (rnd() - 0.5), size * (0.58 + 0.60 * rnd()), size * wide * 0.5, { pitch: (rnd() - 0.42) * 1.3 * wild, roll: (rnd() - 0.5) * 2.0 * wild });
      }
      const [x, y, z, a] = at(1);
      for (let k = 0; k < tuft; k++) this.leaf([x, y, z], a + (tuft > 1 ? k / (tuft - 1) - 0.5 : 0) * 1.9 + 0.3 * (rnd() - 0.5), size * (0.8 + 0.35 * rnd()), size * wide * 0.5, { pitch: (rnd() - 0.4) * 1.2 * wild, roll: (rnd() - 0.5) * 1.6 * wild });
    };
    leaves(main, 0.80, 0.16);
    for (let i = 0; i < sides; i++) {
      const t = 0.06 + (0.80 * i) / sides, [x, y, z, a] = main(t), side = i % 2 ? 1 : -1, angle = a + side * (1.10 - 0.40 * t + 0.45 * (rnd() - 0.5));
      const reach = (0.46 - size * 0.50) * Math.sqrt(Math.max(0.05, 1 - ((y + 0.06 - 0.5) / 0.56) ** 2)) * (0.70 + 0.38 * rnd()), len = Math.max(0.05, reach / Math.max(0.6, Math.abs(Math.sin(angle)))), stem = this.stem([x, y, z], angle, len, -side * 0.4, 0.0045, (rnd() - 0.5) * 0.7 * wild, 2);
      leaves(stem, len, 0.14);
      // A smaller one parts from its middle.
      if (len > size * 1.6) { const [u, v, w, b] = stem(0.45); leaves(this.stem([u, v, w], b + side * (rnd() < 0.5 ? 0.8 : -0.8), len * 0.42, 0, 0.003, 0, 1), len * 0.42, 0.3); }
    }
  }
  // Hanging strands of narrow leaves
  strand({ size, wide }) {
    const { rnd } = this;
    for (let i = 0; i < 6; i++) {
      const l = 0.80 + 0.16 * rnd(), at = this.stem([(i - 2.5) * 0.15 + 0.05 * (rnd() - 0.5), 0, 0.16 * (rnd() - 0.5)], 0.10 * (rnd() - 0.5), l, 0.2 * (rnd() - 0.5), 0.0035, 0, 2), n = 21;
      for (let k = 0; k < n; k++) { const [x, y, z, a] = at((k + 0.4) / n); this.leaf([x, y, z], a + (k % 2 ? 1 : -1) * (0.35 + 0.35 * rnd()), size * (0.75 + 0.4 * rnd()), size * wide * 0.5, { pitch: (rnd() - 0.5) * 1.0, roll: (rnd() - 0.5) * 2.4 }); }
    }
  }
  // Side shoots along a middle one, themselves parted: each is a row of pieces that bristle with needles, and sky shows between them.
  bough({ sides, open, len, piece, wide, level = 0.5, loose = 0.15 }) {
    const { rnd } = this, wild = 1 - level, main = this.stem([0, 0, 0], 0, 0.90, (rnd() - 0.5) * 0.25, 0.0065, 0, 3), half = piece * wide;
    const row = (at, l, from) => { const n = Math.max(1, Math.round((l * (1 - from)) / (piece * 0.88))); for (let k = 0; k < n; k++) { const [x, y, z, a] = at(from + ((1 - from) * k) / n); this.leaf([x, y, z], a + loose * (rnd() - 0.5) * 0.7, ((l * (1 - from)) / n) * 1.10, half * (0.9 + 0.2 * rnd()), { pitch: (rnd() - 0.5) * (0.25 + loose), roll: (rnd() - 0.5) * 2.0 * wild }); } };
    row(main, 0.90, 0.10);
    const subs = [];
    for (let i = 0; i < sides; i++) {
      const t = 0.05 + (0.86 * (i + 0.5 * (rnd() - 0.5))) / sides, [x, y, z, a] = main(Math.max(0, t)), side = i % 2 ? 1 : -1, l = (len * (1 - t) ** 0.7 * Math.min(1, 0.55 + 2.5 * t) + 0.07) * (0.75 + 0.35 * rnd()), angle = a + side * open * (0.95 + 0.2 * rnd() - 0.25 * t) + loose * (rnd() - 0.5), at = this.stem([x, y, z], angle, l, -side * 0.40, 0.0035, (rnd() - 0.5) * 0.6 * wild, 1);
      row(at, l, 0.04);
      for (let u = 0.09 + 0.05 * rnd(), k = 0; u < l - 0.05; u += 0.075 + 0.03 * rnd(), k++) { const [p, q, r, b] = at(u / l), way = k % 2 ? 1 : -1, short = Math.min(0.15, (l - u) * 0.75) * (0.7 + 0.5 * rnd()); subs.push([[p, q, r], b + way * open * 0.85, Math.max(0.05, short)]); }
    }
    for (const [at, a, l] of subs) this.leaf(at, a, l, half * 0.85, { pitch: (rnd() - 0.5) * 0.5, roll: (rnd() - 0.5) * 1.6 * wild });
  }
  // Shoots that end in a brush of long needles, pointing everywhere
  tufts({ many, size }) {
    const { rnd } = this, main = this.stem([0, 0, 0], 0, 0.62, (rnd() - 0.5) * 0.4, 0.011, 0, 3);
    const brush = ([x, y, z], a, rise) => { for (let k = 0; k < 4; k++) this.leaf([x, y, z], a + (rnd() - 0.5) * 0.9, size * (0.85 + 0.3 * rnd()), size * 0.34, { pitch: rise + (rnd() - 0.5) * 0.7, roll: k * 0.8 + rnd() }); };
    brush(main(0.95), main(1)[3], 0);
    for (let i = 0; i < many; i++) {
      const t = 0.12 + (0.80 * i) / many, [x, y, z, a] = main(t), side = i % 2 ? 1 : -1, rise = (rnd() - 0.4) * 1.0, at = this.stem([x, y, z], a + side * (0.7 + 0.5 * rnd()), 0.12 + 0.24 * (1 - t), -side * 0.6, 0.006, rise, 1);
      brush(at(0.85), at(1)[3], rise * 0.8);
    }
  }
  // A quarter of a frond, from its foot (0) to its end (3); stretched across afterwards
  frond(k, { many, wide, drop, open = 1.05 }) {
    const { rnd } = this, end = k === 3;
    this.part([0, -0.01, 0], [0, 1, 0], [0, 0, 1], 1.03, [0.020, 0.013, 0.011, 0.006][k], 4, 0.9);
    for (let i = 0; i < many; i++) for (const side of [1, -1]) {
      const t = (i + 0.5 + 0.35 * (rnd() - 0.5)) / many, foot = k === 0 ? Math.min(1, 0.15 + t * 1.1) : 1, l = (end ? mix(0.90, 0.10, t ** 1.2) : 0.90) * foot, a = side * (open - (end ? 0.7 * t : 0) + 0.12 * (rnd() - 0.5));
      if (k === 0 && t < 0.18) continue;
      const len = Math.min((l * 0.5) / Math.max(0.35, Math.abs(Math.sin(a))), 0.60);
      this.leaf([0, t * 0.98, 0], a, len, wide * 0.5 * Math.max(0.5, foot), { pitch: -drop * (0.5 + 0.7 * rnd()), roll: side * 0.5 * (rnd() - 0.2) });
    }
  }
  rosette({ many }) {
    const { rnd } = this;
    for (let i = 0; i < many; i++) this.leaf([0, 0.30, 0], ((i + rnd()) / many - 0.5) * 4.4, 0.42 + 0.16 * rnd(), 0.017, { pitch: (rnd() - 0.5) * 1.6, roll: (rnd() - 0.5) * 1.2 });
  }
}

// Pictures of grass & flowers, which keep their own way of being drawn
const LAYERS = ["grass", "bloom"];
const layerOf = Object.fromEntries(LAYERS.map((name, i) => [name, i]));
const MEADOW_COLORS = { grass: [150, 150, 122], bloom: [100, 114, 68] };
const SPRAYS = {
  grass: (s) => {
    for (let i = 0; i < 46; i++) {
      const x = 0.06 + 0.88 * s.rnd(), h = 0.38 + 0.60 * s.rnd() ** 1.5, lean = (s.rnd() - 0.5) * 0.7;
      s.stroke(s.rnd(), x, -0.01, lean * 0.6, h, 0.0075 + 0.004 * s.rnd(), { shape: BLADE, bend: lean * 0.7, thin: 0.7, tilt: 0.35 });
      if (i % 9 === 0) { const at = s.stem([x, 0], lean * 0.3, 0.95, lean * 0.4, 0.002, [0.34, 0.29, 0.17]); for (let k = 0; k < 14; k++) s.needles(...at(0.82 + 0.013 * k), 2, 0.035, 0.5, 0.003); }
    }
  },
  bloom: (s) => {
    // Petals are gray here: they take the color of their plant.
    for (let i = 0; i < 9; i++) {
      const at = s.stem([0.5 + 0.7 * (i / 8 - 0.5), 0], (i / 8 - 0.5) * 0.4, 0.5 + 0.42 * s.rnd(), 0.2 * (s.rnd() - 0.5), 0.0035, [0.10, 0.14, 0.05]), [x, y] = at(1), a = s.rnd() * 6;
      for (let k = 0; k < 7; k++) { const [u, v, b] = at(0.08 + 0.09 * k); s.stroke(0.3, u, v, b + (k % 2 ? 0.9 : -0.9), 0.10, 0.012); }
      const squash = 0.6 + 0.4 * s.rnd();
      for (let k = 0; k < 9; k++) { const b = a + k * 0.698; s.stroke(1.1 + 0.001 * k, x, y, b, 0.052 * mix(1, Math.abs(Math.sin(b)), 1 - squash), 0.013, { color: [0.72, 0.72, 0.72], thin: 0.7 }); }
      s.stroke(1.2, x, y - 0.012, 0, 0.024, 0.012, { color: [0.50, 0.32, 0.04], thin: 0.1 });
    }
  },
};

const LEAF_PAINTER = [`#version 300 es
precision highp float;
layout(location = 0) in vec4 aPlace; // x, y, angle, length
layout(location = 1) in vec4 aForm; // half-width, shape, lobes, how deep they are
layout(location = 2) in vec4 aColor; // color, light that gets through
layout(location = 3) in vec3 aTilt; // slope of the whole leaf, bend
uniform float uPx;
out vec2 vAt; // across, along
flat out vec4 vPlace, vForm, vColor;
flat out vec3 vTilt;
void main() {
  vec2 dir = vec2(sin(aPlace.z), cos(aPlace.z)), side = vec2(dir.y, -dir.x);
  vec2 c = vec2((gl_VertexID & 1) * 2 - 1, gl_VertexID >> 1);
  float reach = aForm.x * (aForm.y > 3.5 ? 1.25 : 1.1) + abs(aTilt.z) * aPlace.w + 1.5 / uPx;
  vAt = vec2(c.x * reach, mix(-0.03, 1.03, c.y));
  vPlace = aPlace; vForm = aForm; vColor = aColor; vTilt = aTilt;
  gl_Position = vec4((aPlace.xy + side * vAt.x + dir * vAt.y * aPlace.w) * 2.0 - 1.0, 0.0, 1.0);
}`, `#version 300 es
precision highp float;
in vec2 vAt;
flat in vec4 vPlace, vForm, vColor;
flat in vec3 vTilt;
uniform float uPx;
layout(location = 0) out vec4 outColor;
layout(location = 1) out vec4 outShape;
void main() {
  float k = vAt.y, across = (vAt.x - vTilt.z * k * k * vPlace.w) / vForm.x, x = abs(across);
  float w = 1.0, light = 1.0, thin = vColor.w;
  vec2 slope = vec2(0.0);
  if (vForm.y < 0.5) {
    // A stalk, then the blade, folded along its middle vein & a little wavy
    float b = clamp((k - 0.09) / 0.91, 0.0, 1.0);
    w = pow(sin(3.1416 * pow(b, 0.78)), 0.8) * (1.0 - vForm.w * (0.5 + 0.5 * cos(b * vForm.z * 6.2832)) * step(0.5, vForm.z)) * (1.0 - 0.07 * fract(b * 13.0));
    w = max(w, 0.05 * step(k, 0.2));
    float vein = 1.0 - smoothstep(0.0, 0.07, x), ribs = cos((b * 8.0 - x * 1.4) * 6.2832), rib = smoothstep(0.80, 1.0, ribs);
    slope = vec2(sign(across) * 0.32 + across * 0.35, 0.45 * (k - 0.5) + 0.08 * ribs);
    light = 1.0 + 0.32 * vein + 0.05 * ribs + 0.12 * rib - 0.16 * x;
    thin *= 1.0 - 0.6 * vein - 0.25 * rib;
  } else if (vForm.y > 3.5) {
    // Five lobes that part from the stalk, with pointed teeth
    vec2 q = vec2((vAt.x - vTilt.z * k * k * vPlace.w) / vPlace.w, k - 0.30);
    float a = atan(q.x, q.y), r = length(q), side = abs(a), lobe = 0.0, vein = 0.0;
    for (int i = 0; i < 3; i++) {
      float at = i == 0 ? 0.0 : i == 1 ? 0.88 : 1.85, far = i == 0 ? 0.68 : i == 1 ? 0.60 : 0.40, d = side - at;
      lobe = max(lobe, far * (1.0 - 1.35 * pow(abs(d), 0.9)) + 0.045 * (1.0 - abs(fract(r * 9.0) * 2.0 - 1.0)) * smoothstep(0.12, 0.3, r));
      vein = max(vein, (1.0 - smoothstep(0.0, 0.014, abs(sin(d)) * r)) * step(abs(d), 1.0));
    }
    lobe = max(lobe, 0.17);
    float stalk = step(k, 0.32) * step(abs(q.x), 0.012);
    float cover = max(clamp((lobe - r) * vPlace.w * uPx + 0.5, 0.0, 1.0), stalk);
    if (cover <= 0.0) discard;
    outColor = vec4(vColor.rgb * (1.0 + 0.30 * vein - 0.25 * r * 0.6 + 0.10), 1.0) * cover;
    outShape = vec4(clamp(vec2(sign(q.x) * 0.25 * cos(side * 3.5) + vTilt.x, 0.30 * (r - 0.3) + vTilt.y) * 0.5 + 0.5, 0.0, 1.0), thin * (1.0 - 0.6 * vein), 1.0) * cover;
    return;
  } else {
    w = vForm.y < 1.5 ? 1.0 - k * k * k : vForm.y < 2.5 ? 1.0 - 0.25 * k : pow(max(1.0 - k, 0.0), 0.65) * smoothstep(-0.05, 0.12, k);
    slope = vec2(vForm.y < 2.5 ? across * 0.9 : sign(across) * 0.35, 0.0);
    light = vForm.y < 2.5 ? 1.0 : 1.0 - 0.18 * step(across, 0.0) + 0.25 * k;
  }
  float cover = clamp((w - x) * vForm.x * uPx + 0.5, 0.0, 1.0) * step(0.0, k + 0.02) * step(k, 1.0);
  if (cover <= 0.0) discard;
  vec2 dir = vec2(sin(vPlace.z), cos(vPlace.z));
  slope = slope.x * vec2(dir.y, -dir.x) + slope.y * dir + vTilt.xy;
  outColor = vec4(vColor.rgb * light, 1.0) * cover;
  outShape = vec4(clamp(slope * 0.5 + 0.5, 0.0, 1.0), thin, 1.0) * cover;
}`];


// Bark goes around the trunk & along it without a seam: its noise repeats. A picture is about 1 m wide.
const BARKS = {
  barkRidges: { bumpy: 9, high: `
    // Long plates that part & meet again, split by finer cracks & torn across
    vec2 q = p + vec2(0.055, 0.05) * (vec2(fbm(p, vec2(5.0, 4.0), 1.0), fbm(p, vec2(4.0, 6.0), 5.0)) - 0.5) + vec2(0.014, 0.0) * (fbm(p, vec2(18.0, 24.0), 7.0) - 0.5);
    q.y += 0.26 * (noise(p, vec2(21.0, 1.0), 51.0) - 0.5) + 0.06 * (noise(p, vec2(43.0, 3.0), 53.0) - 0.5); // each ridge at its own height
    float a = abs(noise(q, vec2(17.0, 4.0), 3.0) - 0.5), b = abs(noise(q, vec2(31.0, 9.0), 9.0) - 0.5), e = abs(noise(q, vec2(24.0, 5.0), 13.0) - 0.5);
    float plate = smoothstep(-0.02, 0.13, a) * smoothstep(-0.05, 0.10, e), split = smoothstep(0.0, 0.14, b);
    return plate * (0.55 + 0.33 * split) * (0.72 + 0.55 * fbm(p, vec2(34.0, 12.0), 17.0)) + 0.10 * noise(p, vec2(70.0, 40.0), 23.0);`, tone: `
    c = mix(vec3(0.080, 0.065, 0.052), mix(vec3(0.150, 0.124, 0.098), vec3(0.200, 0.180, 0.150), n), smoothstep(0.02, 0.62, h)) * (0.7 + 0.6 * fine);
    c = mix(c, vec3(0.115, 0.135, 0.060), 0.45 * smoothstep(0.52, 0.72, fbm(vUV, vec2(7.0, 5.0), 81.0)) * h);` },
  barkPlates: { bumpy: 8, high: `
    vec2 q = p + vec2(0.09, 0.07) * (vec2(fbm(p, vec2(6.0, 5.0), 1.0), fbm(p, vec2(5.0, 6.0), 5.0)) - 0.5) + vec2(0.03, 0.02) * (vec2(noise(p, vec2(40.0, 30.0), 21.0), noise(p, vec2(34.0, 40.0), 25.0)) - 0.5), c = cells(q, vec2(10.0, 4.0), 3.0), d = cells(q, vec2(19.0, 11.0), 9.0);
    // Cracks wide open here, closed there: plates join into larger ones & long furrows run between them. Each is a pile of thin scales.
    float furrow = abs(noise(q, vec2(9.0, 2.0), 31.0) - 0.5), shut = smoothstep(0.38, 0.66, noise(p, vec2(13.0, 9.0), 27.0));
    float plate = mix(smoothstep(-0.04, 0.34, c.y - c.x), 0.86, 0.85 * shut) * (0.70 + 0.30 * smoothstep(0.0, 0.28, d.y - d.x)) * (0.35 + 0.65 * smoothstep(0.0, 0.10, furrow));
    float scale = fbm(q, vec2(20.0, 11.0), 13.0) * 5.0;
    return plate * (0.46 + 0.42 * (floor(scale) + smoothstep(0.55, 1.0, scale - floor(scale))) / 4.0) + 0.18 * fbm(p, vec2(30.0, 34.0), 17.0);`, tone: `
    c = mix(vec3(0.078, 0.052, 0.039), mix(vec3(0.200, 0.105, 0.060), vec3(0.185, 0.140, 0.108), smoothstep(0.35, 0.70, n)), smoothstep(0.08, 0.62, h)) * (0.6 + 0.8 * fine);` },
  barkFlakes: { bumpy: 5, high: `
    vec2 q = p + vec2(0.03, 0.03) * (fbm(p, vec2(6.0, 8.0), 1.0) - 0.5);
    float a = noise(q, vec2(9.0, 7.0), 3.0), b = noise(q, vec2(21.0, 15.0), 9.0);
    return 0.40 + 0.25 * floor(a * 4.0) / 4.0 + 0.20 * floor(b * 3.0) / 3.0 + 0.10 * fbm(p, vec2(30.0, 24.0), 7.0);`, tone: `
    c = mix(vec3(0.170, 0.075, 0.034), vec3(0.330, 0.165, 0.080), smoothstep(0.35, 0.85, h)) * (0.72 + 0.5 * fine);
    c = mix(c, vec3(0.260, 0.200, 0.140), 0.5 * smoothstep(0.55, 0.75, n));` },
  barkScales: { bumpy: 5, high: `
    // Scales of all sizes, some large & flat, some small, between long shallow furrows; here & there the bark is still smooth.
    vec2 q = p + vec2(0.07, 0.10) * (vec2(fbm(p, vec2(7.0, 5.0), 1.0), fbm(p, vec2(6.0, 7.0), 5.0)) - 0.5) + vec2(0.02, 0.03) * (vec2(noise(p, vec2(38.0, 26.0), 21.0), noise(p, vec2(30.0, 34.0), 25.0)) - 0.5);
    vec2 c = cells(q, vec2(11.0, 5.0), 3.0), d = cells(q, vec2(23.0, 12.0), 9.0);
    float furrow = smoothstep(0.0, 0.13, abs(noise(q, vec2(13.0, 3.0), 31.0) - 0.5)), young = smoothstep(0.42, 0.66, fbm(p, vec2(5.0, 4.0), 41.0));
    float scale = mix(smoothstep(-0.05, 0.36, c.y - c.x) * (0.70 + 0.30 * smoothstep(0.0, 0.30, d.y - d.x)), 0.80, 0.7 * young) * (0.45 + 0.55 * furrow);
    return scale * (0.52 + 0.55 * fbm(q, vec2(14.0, 9.0), 17.0)) + 0.16 * fbm(p, vec2(34.0, 40.0), 19.0);`, tone: `
    c = mix(vec3(0.080, 0.062, 0.050), mix(vec3(0.140, 0.110, 0.088), vec3(0.175, 0.156, 0.134), n), smoothstep(0.10, 0.85, h)) * (0.7 + 0.6 * fine);
    c = mix(c, vec3(0.175, 0.190, 0.150), 0.45 * smoothstep(0.55, 0.70, fbm(vUV, vec2(9.0, 7.0), 91.0)));` },
  barkSmooth: { bumpy: 4, high: `
    float eye = noise(p, vec2(9.0, 7.0), 33.0);
    return 0.45 + 0.24 * fbm(p, vec2(5.0, 16.0), 3.0) + 0.16 * noise(p, vec2(9.0, 60.0), 8.0) + 0.12 * fbm(p, vec2(40.0, 40.0), 5.0) - 0.10 * smoothstep(0.80, 0.90, eye);`, tone: `
    c = mix(vec3(0.080, 0.074, 0.062), vec3(0.170, 0.160, 0.138), smoothstep(0.25, 0.80, h)) * (0.8 + 0.4 * fine);
    c *= mix(0.74, 1.08, smoothstep(0.25, 0.70, fbm(vUV, vec2(8.0, 2.0), 131.0)));
    c = mix(c, vec3(0.215, 0.225, 0.185), 0.45 * smoothstep(0.50, 0.68, fbm(vUV, vec2(9.0, 8.0), 91.0) + 0.10 * (fine - 0.5)));
    c = mix(c, vec3(0.130, 0.150, 0.070), 0.50 * smoothstep(0.52, 0.75, fbm(vUV, vec2(5.0, 4.0), 81.0)));` },
  barkBirch: { bumpy: 5, high: `
    // Scars of old branches: a few dark wedges of all sizes under a raised brow; thin dashes across; papery sheets that peel
    vec2 q = p * vec2(3.0, 7.0), i = floor(q); float scar = 0.0;
    for (int k = 0; k < uOctaves * 2 + 1; k++) {
      vec2 o = i + vec2(float(k) - 3.0 * floor(float(k) / 3.0), floor(float(k) / 3.0)) - 1.0;
      float some = hash(o, vec2(3.0, 7.0), 71.0), big = 0.14 + 0.36 * hash(o, vec2(3.0, 7.0), 73.0) * some;
      vec2 r = q - o - 0.2 - 0.6 * vec2(hash(o, vec2(3.0, 7.0), 75.0), hash(o, vec2(3.0, 7.0), 77.0));
      r.x *= 0.7 + 0.5 * some;
      r.y = r.y * 1.5 + (0.75 * some - 0.35) * abs(r.x) + 0.34 * (fbm(p, vec2(13.0, 46.0), 45.0) - 0.5);
      scar = max(scar, step(0.45, some) * (1.0 - smoothstep(0.35, 1.10, length(r * vec2(0.62, 1.5)) / big)));
    }
    float dash = smoothstep(0.62, 0.74, noise(p, vec2(7.0, 110.0), 21.0)) * smoothstep(0.25, 0.5, noise(p, vec2(5.0, 13.0), 25.0));
    return 0.62 + 0.10 * fbm(p, vec2(4.0, 52.0), 3.0) - 0.24 * dash - 0.55 * scar;`, tone: `
    c = mix(vec3(0.050, 0.044, 0.038), mix(vec3(0.40, 0.35, 0.29), vec3(0.54, 0.52, 0.48), n), smoothstep(0.24, 0.50, h)) * (0.84 + 0.28 * fine) * mix(0.86, 1.05, fbm(vUV, vec2(3.0, 9.0), 131.0));` },
  barkFibres: { bumpy: 8, high: `
    // Long strips that part & meet, in shallow relief
    vec2 q = p + vec2(0.05, 0.0) * (fbm(p, vec2(4.0, 2.0), 1.0) - 0.5) + vec2(0.010, 0.0) * (fbm(p, vec2(24.0, 9.0), 7.0) - 0.5);
    q.y += 0.55 * (noise(p, vec2(19.0, 1.0), 51.0) - 0.5) + 0.12 * (noise(p, vec2(41.0, 3.0), 53.0) - 0.5); // each strip at its own height
    float a = abs(noise(q, vec2(15.0, 2.0), 31.0) - 0.5), b = abs(noise(q, vec2(33.0, 4.0), 37.0) - 0.5), e = noise(q, vec2(90.0, 6.0), 41.0);
    return (0.30 + 0.70 * smoothstep(-0.03, 0.14, a)) * (0.52 + 0.48 * smoothstep(-0.02, 0.13, b)) * (0.68 + 0.42 * e) + 0.05;`, tone: `
    c = mix(vec3(0.074, 0.052, 0.039), mix(vec3(0.165, 0.115, 0.084), vec3(0.185, 0.155, 0.126), n), smoothstep(0.12, 0.78, h)) * (0.7 + 0.6 * fine);` },
  barkTwisted: { bumpy: 7, high: `
    vec2 q = p + vec2(0.10, 0.02) * (fbm(p, vec2(3.0, 3.0), 1.0) - 0.5), c = cells(q, vec2(17.0, 11.0), 3.0);
    float a = abs(noise(q, vec2(7.0, 2.0), 11.0) - 0.5);
    return (0.35 + 0.65 * smoothstep(0.0, 0.22, a)) * (0.40 + 0.60 * smoothstep(0.0, 0.25, c.y - c.x)) * (0.75 + 0.45 * fbm(p, vec2(26.0, 20.0), 17.0));`, tone: `
    c = mix(vec3(0.050, 0.043, 0.036), mix(vec3(0.145, 0.128, 0.105), vec3(0.205, 0.195, 0.170), n), smoothstep(0.05, 0.75, h)) * (0.7 + 0.6 * fine);
    c = mix(c, vec3(0.235, 0.215, 0.110), 0.35 * smoothstep(0.62, 0.70, fbm(vUV, vec2(11.0, 9.0), 91.0)));` },
  barkPalm: { bumpy: 6, high: `
    float r = p.y * 9.0 + 0.5 * noise(p, vec2(5.0, 3.0), 3.0);
    return 0.25 + 0.6 * pow(fract(r), 0.7) * (0.7 + 0.4 * fbm(p, vec2(30.0, 6.0), 7.0)) - 0.22 * smoothstep(0.68, 0.80, noise(p, vec2(26.0, 5.0), 13.0));`, tone: `
    c = mix(vec3(0.060, 0.048, 0.036), vec3(0.250, 0.220, 0.178), h) * (0.7 + 0.6 * fine);` },
  barkFern: { bumpy: 9, high: `
    vec2 q = vec2(p.x * 7.0, p.y * 9.0), i = floor(q);
    q.x += 0.5 * mod(i.y, 2.0);
    vec2 f = fract(q) - 0.5;
    float leaf = 1.0 - smoothstep(0.20, 0.46, abs(f.x) + 0.6 * abs(f.y + 0.1));
    return 0.25 + 0.45 * leaf * (0.6 + 0.4 * f.y) + 0.45 * noise(p, vec2(60.0, 12.0), 11.0) * noise(p, vec2(22.0, 9.0), 5.0);`, tone: `
    c = mix(vec3(0.026, 0.018, 0.012), vec3(0.165, 0.118, 0.078), smoothstep(0.15, 0.80, h)) * (0.7 + 0.6 * fine);` },
  barkBamboo: { bumpy: 4, high: `
    float f = fract(p.y);
    return 0.50 + 0.30 * (smoothstep(0.035, 0.012, abs(f - 0.5)) - smoothstep(0.02, 0.0, abs(f - 0.46))) + 0.05 * fbm(p, vec2(30.0, 3.0), 3.0);`, tone: `
    c = mix(vec3(0.125, 0.185, 0.052), vec3(0.230, 0.250, 0.085), n) * (0.8 + 0.4 * fine) * (0.8 + 0.4 * smoothstep(0.45, 0.55, h));
    c = mix(c, vec3(0.34, 0.35, 0.27), 0.6 * smoothstep(0.05, 0.02, abs(fract(vUV.y) - 0.42)));` },
  cactus: { bumpy: 7, high: `
    return pow(abs(sin(p.x * 25.1327)), 0.7) * 0.9 + 0.06 * fbm(p, vec2(16.0, 16.0), 3.0);`, tone: `
    c = mix(vec3(0.040, 0.070, 0.028), vec3(0.135, 0.190, 0.085), h);
    // Clusters of spines on the ribs
    vec2 q = vec2(fract(vUV.x * 8.0) - 0.5, fract(vUV.y * 18.0) - 0.5);
    float spines = 1.0 - smoothstep(0.05, 0.16, length(q * vec2(1.0, 0.7)) + 0.08 * fine);
    c = mix(c, vec3(0.45, 0.40, 0.30), 0.8 * spines);
    open = 0.5 + 0.5 * h;` },
  barkTwig: { bumpy: 3, high: `
    return 0.5 + 0.35 * fbm(p, vec2(6.0, 10.0), 3.0);`, tone: `
    c = mix(vec3(0.090, 0.068, 0.048), vec3(0.175, 0.145, 0.112), h) * (0.8 + 0.4 * fine);` },
};
const BARK_NAMES = Object.keys(BARKS), barkOf = Object.fromEntries(BARK_NAMES.map((name, i) => [name, i]));
const barkPainter = ({ high, tone, bumpy }) => compile(FULLSCREEN_VS, `#version 300 es
precision highp float;
precision highp int;
in vec2 vUV;
layout(location = 0) out vec4 outColor;
layout(location = 1) out vec4 outShape;
// Whole numbers of cells: neither integers nor "%", which take the compiler many seconds
float hash(vec2 p, vec2 per, float salt) {
  p -= per * floor(p / per);
  vec3 q = fract(vec3(p.xyx) * 0.1031 + salt * 0.0717);
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}
float noise(vec2 p, vec2 per, float salt) {
  p *= per;
  vec2 i = floor(p), f = p - i;
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i, per, salt), hash(i + vec2(1.0, 0.0), per, salt), f.x), mix(hash(i + vec2(0.0, 1.0), per, salt), hash(i + vec2(1.0, 1.0), per, salt), f.x), f.y);
}
uniform int uOctaves; // always 4: a loop whose end is not known in advance compiles ten times faster
float fbm(vec2 p, vec2 per, float salt) {
  float sum = 0.0, share = 0.53;
  for (int k = 0; k < uOctaves; k++) { sum += share * noise(p, per, salt + float(k)); per *= 2.0; share *= 0.5; }
  return sum;
}
// Distances to the closest two of scattered points
vec2 cells(vec2 p, vec2 per, float salt) {
  p *= per;
  vec2 i = floor(p), best = vec2(8.0);
  for (int k = 0; k < uOctaves * 2 + 1; k++) {
    vec2 o = i + vec2(float(k) - 3.0 * floor(float(k) / 3.0), floor(float(k) / 3.0)) - 1.0;
    float d = length(o + 0.15 + 0.7 * vec2(hash(o, per, salt), hash(o, per, salt + 7.0)) - p);
    best = d < best.x ? vec2(d, best.x) : vec2(best.x, min(best.y, d));
  }
  return best;
}
// 1 but in cracks that run along the trunk, each open here & closed there, so that the ridges between them part & meet
float fissures(vec2 p, float many, float often, float salt, float wide) {
  float sum = 1.0;
  for (int k = 0; k < uOctaves / 2; k++) {
    float x = p.x * many + 0.5 * float(k), i = floor(x + 0.5), open = noise(vec2((i + 0.5) / many, p.y), vec2(many, often), salt + 5.0 * float(k));
    sum *= 1.0 - smoothstep(0.42, 0.62, open) * (1.0 - smoothstep(0.02, wide * open, abs(x - i)));
  }
  return sum;
}
float high(vec2 p) {${high}
}
void main() {
  float h = high(vUV);
  vec2 slope = -2.0 * vec2(dFdx(h), dFdy(h)) * ${bumpy.toFixed(1)} * ${LEAF_PX}.0 / 512.0;
  float n = fbm(vUV, vec2(5.0, 5.0), 61.0), fine = fbm(vUV, vec2(40.0, 24.0), 71.0);
  vec3 c; float open = smoothstep(-0.35, 0.6, h);${tone}
  outColor = vec4(c, 1.0);
  outShape = vec4(clamp(slope * 0.5 + 0.5, 0.0, 1.0), open, 1.0);
}`, ["uOctaves"]);

// Each smaller version is made from the large drawing. What lies around leaves takes the color of the nearest ones, or
// smaller versions would have dark fringes.
const albumFinish = compile(FULLSCREEN_VS, `#version 300 es
precision highp float;
in vec2 vUV;
uniform sampler2D uColor, uOther;
uniform float uFirst;
out vec4 outColor;
void main() {
  float cover = textureLod(uColor, vUV, uFirst).a;
  vec4 c = vec4(0.0), s = vec4(0.0);
  for (float l = uFirst; l < 11.0 && c.a < 0.02; l += 1.0) { c = textureLod(uColor, vUV, l); s = textureLod(uOther, vUV, l); }
  float whole = max(c.a, 1e-3);
  outColor = vec4(s.rgb / whole, s.a / whole * cover);
}`, ["uColor", "uOther", "uFirst"]);
const albumShape = compile(FULLSCREEN_VS, `#version 300 es
precision highp float;
in vec2 vUV;
uniform sampler2D uColor, uOther;
uniform float uFirst;
out vec4 outColor;
void main() {
  vec4 c = vec4(0.0), s = vec4(0.0);
  for (float l = uFirst; l < 11.0 && c.a < 0.02; l += 1.0) { c = textureLod(uColor, vUV, l); s = textureLod(uOther, vUV, l); }
  outColor = s / max(c.a, 1e-3);
}`, ["uColor", "uOther", "uFirst"]);

// Two arrays of pictures, whose layers are painted one by one, as they are needed: `draw` paints `over` times larger & leaves
// nothing where there is nothing. The second array may be coarser (`half`).
const blankVao = gl.createVertexArray();
function album({ w, h, count, over = 1, levels, wrap = gl.CLAMP_TO_EDGE, half = 0, smoothly = false }) {
  const formats = [gl.SRGB8_ALPHA8, gl.RGBA8];
  const texture = (kind, inner, i) => {
    const tex = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(kind, tex);
    if (kind === gl.TEXTURE_2D_ARRAY) gl.texStorage3D(kind, levels - (i ? half : 0), inner, w >> (i ? half : 0), h >> (i ? half : 0), count);
    else gl.texStorage2D(kind, Math.floor(Math.log2(Math.min(w, h) * over)) + 1, inner, w * over, h * over);
    gl.texParameteri(kind, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(kind, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(kind, gl.TEXTURE_WRAP_S, wrap);
    gl.texParameteri(kind, gl.TEXTURE_WRAP_T, wrap);
    if (anisoExt && smoothly && kind === gl.TEXTURE_2D_ARRAY) gl.texParameterf(kind, anisoExt.TEXTURE_MAX_ANISOTROPY_EXT, Math.min(4, maxAniso));
    return tex;
  };
  const rough = formats.map((f) => texture(gl.TEXTURE_2D, f)), fair = formats.map((f, i) => texture(gl.TEXTURE_2D_ARRAY, f, i)), both = [gl.COLOR_ATTACHMENT0, gl.COLOR_ATTACHMENT1];
  const depth = gl.createRenderbuffer(), [from, into] = [gl.createFramebuffer(), gl.createFramebuffer()];
  gl.bindRenderbuffer(gl.RENDERBUFFER, depth);
  gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_COMPONENT24, w * over, h * over);
  gl.bindFramebuffer(gl.FRAMEBUFFER, from);
  rough.forEach((tex, i) => gl.framebufferTexture2D(gl.FRAMEBUFFER, both[i], gl.TEXTURE_2D, tex, 0));
  gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depth);
  gl.drawBuffers(both);
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  return {
    color: fair[0], shape: fair[1], w: w * over, h: h * over,
    paint(layer, draw) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, from);
      gl.viewport(0, 0, w * over, h * over);
      gl.disable(gl.CULL_FACE);
      gl.disable(gl.BLEND);
      gl.disable(gl.SAMPLE_ALPHA_TO_COVERAGE);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      draw();
      gl.disable(gl.BLEND);
      gl.disable(gl.DEPTH_TEST);
      rough.forEach((tex, i) => { gl.activeTexture(gl.TEXTURE0 + i); gl.bindTexture(gl.TEXTURE_2D, tex); gl.generateMipmap(gl.TEXTURE_2D); });
      gl.bindFramebuffer(gl.FRAMEBUFFER, into);
      gl.bindVertexArray(blankVao);
      fair.forEach((tex, i) => {
        const { program: p, loc: at } = i ? albumShape : albumFinish, step = i ? half : 0;
        gl.useProgram(p);
        gl.uniform1i(at.uColor, 0);
        gl.uniform1i(at.uOther, i);
        for (let level = 0; level < levels - step; level++) {
          gl.framebufferTextureLayer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, tex, level, layer);
          gl.viewport(0, 0, Math.max(1, (w >> step) >> level), Math.max(1, (h >> step) >> level));
          gl.uniform1f(at.uFirst, Math.log2(over) + step + level);
          gl.drawArrays(gl.TRIANGLES, 0, 3);
        }
      });
      gl.activeTexture(gl.TEXTURE0);
      gl.enable(gl.DEPTH_TEST);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.bindVertexArray(null);
    },
    // Once all is painted
    close() { for (const f of [from, into]) gl.deleteFramebuffer(f); for (const tex of rough) gl.deleteTexture(tex); gl.deleteRenderbuffer(depth); },
  };
}

const leafPainter = compile(...LEAF_PAINTER, ["uPx"]), barkPainters = BARK_NAMES.map((name) => barkPainter(BARKS[name]));

// How each species wears its bark: the second one covers thin branches (way 0 & 2) or what is high above the ground (1); black
// foot of birches (2). "turns": how readily its leaves turn yellow before the others.
const LOOKS = [
  ["barkTwig", 0, 0], ["barkFlakes", 1, 0], ["barkTwig", 0, 0.7], ["barkScales", 0, 0], ["barkFibres", 0, 0], ["barkTwig", 0, 0], ["barkFlakes", 1, 0], // Spruce to stone pine
  ["barkSmooth", 0, 0.4], ["barkSmooth", 0, 0.6], ["barkSmooth", 0, 1], ["barkTwig", 2, 1], ["barkSmooth", 0, 0.8], ["barkTwig", 0, 0.2], ["barkSmooth", 0, 0], ["barkSmooth", 0, 0], ["barkSmooth", 0, 0], // Oak to magnolia
  ["barkTwig", 0, 0], ["barkSmooth", 0, 0], ["barkSmooth", 0, 0.1], ["barkSmooth", 0, 0], ["barkSmooth", 0, 0], ["barkSmooth", 0, 0], // Umbrella thorn to fig
  ["barkPalm", 0, 0], ["barkPalm", 0, 0], ["barkSmooth", 0, 0], ["barkFern", 0, 0], ["barkBamboo", 0, 0.1], ["cactus", 0, 0], ["barkFern", 0, 0], ["barkTwisted", 0, 0], // Palms to saxaul
  ["barkTwig", 0, 0.3], ["barkTwig", 0, 0], ["barkTwig", 0, 0], ["barkTwig", 0, 0], ["barkTwig", 0, 0],
].map(([thin, way, turns]) => ({ thin, way, turns }));
const FINE_PIECES = 40; // pieces of wood whose bark stands out from close

// ---------------- Shaders ----------------
const OFFSET_MAX = 1.5; // farthest corner of a spray from its middle, in heights
// Whole plants up to this many heights away, and at most as many metres; pictures beyond
const NEAR_SIZES = QUALITY === 2 ? 13 : 8;
const NEAR_M = QUALITY === 2 ? 420 : 200;
// Twigs drawn at some distance, in heights: MOST_TWIGS up to `fullSizes`, then fewer & larger, never less than LEAST_TWIGS.
// A lone tree keeps them all farther than those of a dense wood, see `settleDetail`.
const MOST_TWIGS = QUALITY === 2 ? 4800 : 1800;
// Bushes, made of few twigs, keep them farther: drawn with a handful of large ones, they look like lettuces.
const FEW_CARDS = 700, FARTHER = 2.2;
const LEAST_TWIGS = QUALITY === 2 ? 170 : 110;
const FEWER_TWIGS = 1.75;
const FULL_SIZES = QUALITY === 2 ? [0.75, 4.0] : [0.45, 2.4];
const TWIG_BUDGET = QUALITY === 2 ? 6.0e5 : 2.5e5; // twigs of all plants around, in view or not
let fullSizes = FULL_SIZES[1];
// Radius of the thinnest branches drawn (pixels): in a dense wood nobody misses them.
const thinnest = () => Math.max(0.30, Math.min(0.65, 0.76 - 0.15 * fullSizes));
const twigLeavesM = () => (QUALITY === 2 ? 6.4 + 4.2 * clamp01((fullSizes - 1.5) / 2.5) : 3); // closer than that, twigs are made of real leaves (farther for a lone tree),
const TWIG_FOLDS_M = QUALITY === 2 ? 2.6 : 1.5; // folded ones closer still
const BARK_M = QUALITY === 2 ? 22 : 10; // closer than that, the relief of the bark stands out
const STONE_M = 210; // stones are whole up to that far, and that many sizes
const STONE_SIZES = 45; // stones have few sides: whole, they cost no more than their picture
const GRASS_FULL_M = QUALITY === 2 ? 20 : 10;
const FEWER = 1.2;
const twigsAt = (away, full = fullSizes) => Math.max(LEAST_TWIGS, Math.min(MOST_TWIGS, MOST_TWIGS * (full / away) ** FEWER_TWIGS));
// How many pieces of wood of a plant are thicker than that: they come from the thickest to the thinnest.
const piecesAbove = ({ thin }, least) => { let a = 0, b = thin.length; while (a < b) { const m = (a + b) >> 1; if (thin[m] > least) a = m + 1; else b = m; } return a; };

const TREE_PLACE = `
layout(location = 4) in vec2 iUV;
layout(location = 5) in float iHeight;
layout(location = 6) in vec4 iFour; // kind, size (log), turn, height of the trees around it (log): cards want them by fours
#define iShape iFour.yzw
layout(location = 7) in vec4 iColor; // tint, how much of the ground around lies under trees

uniform mat4 uViewProjRot;
uniform vec3 uCenter;
uniform vec3 uFromCam;
uniform int uFace;
uniform vec2 uOrigin;
uniform float uStep;
uniform float uReliefScale;
uniform float uMetre;
uniform vec3 uLightDir;
uniform vec3 uRange; // whole models up to x sizes away, at most y; nothing beyond z
uniform sampler2D uGround;
uniform sampler2D uRocks;

float chance(float salt) { return fract(iShape.y * 255.0 * 0.61803 + iUV.x * 911.0 * salt); }

// Color of the ground of a tile, as painted by app.js
vec3 groundTone() {
  vec3 c = textureLod(uGround, iUV, 1.0).rgb;
  float green = smoothstep(-0.01, 0.05, c.g - max(c.r, c.b));
  return toLinear(mix(c, mix(vec3(dot(c, vec3(0.299, 0.587, 0.114))), c, 0.62) * vec3(1.16, 1.02, 0.86), green));
}
vec3 stoneTone() {
  vec3 rock = textureLod(uRocks, iUV, 1.0).rgb;
  return toLinear(rock.r > 0.004 ? rock : iColor.rgb) * (0.80 + 0.40 * chance(1.0));
}
// What multiplies the colors of the leaves: no two trees are alike. "far" is 1 where only the ground tells of the woods.
// "mean" is the color of its leaves; "turns": how readily they turn yellow before the others.
vec3 leafTone(float far, vec3 mean, float turns) {
  vec3 tone = pow(iColor.rgb / 0.88, vec3(1.5)) * mix(vec3(0.88, 0.94, 1.00), vec3(1.12, 1.03, 0.90), chance(1.0)) * mix(0.82, 1.14, chance(41.0));
  if (chance(3.0) < 0.02 * turns) tone *= mix(vec3(1.25, 1.05, 0.75), vec3(1.9, 1.15, 0.6), chance(5.0));
  return tone * mix(vec3(1.0), clamp(groundTone() / mean, 0.3, 2.2), 0.85 * far);
}

vec3 cubeAxisU(int f) {
  if (f == 0) return vec3(0.0, 0.0, -1.0);
  if (f == 1) return vec3(0.0, 0.0, 1.0);
  return vec3(f == 5 ? -1.0 : 1.0, 0.0, 0.0);
}
vec3 cubeAxisV(int f) {
  if (f == 2) return vec3(0.0, 0.0, -1.0);
  if (f == 3) return vec3(0.0, 0.0, 1.0);
  return vec3(0.0, 1.0, 0.0);
}

${SUN_SHADE}
flat out vec2 vShade; // share of the sun & of the sky that reaches the foot
vec3 foot, up, east, north;
float size, dist, nearEnd, broad;
vec4 relief;
void place() {
  // Same position as the ground of the tile, see app.js
  vec2 fromMid = (iUV - 0.5) * uStep;
  vec2 mid = uOrigin + 0.5 * uStep;
  vec3 e = (cubeAxisU(uFace) * fromMid.x + cubeAxisV(uFace) * fromMid.y) / sqrt(1.0 + dot(mid, mid));
  float q = 2.0 * dot(uCenter, e) + dot(e, e);
  float root = sqrt(1.0 + q);
  vec3 shift = e - (uCenter + e) * (q / (root * (1.0 + root)));
  up = uCenter + shift;
  foot = uFromCam + shift + up * (iHeight * uReliefScale);
  dist = length(foot);
  size = 0.1 * exp2(iShape.x * 255.0 / 28.0) * uMetre;
  nearEnd = min(max(size * uRange.x, 25.0 * uMetre), uRange.y);
  size *= 1.0 - smoothstep(0.75 * uRange.z, uRange.z, dist);
  broad = 0.86 + 0.28 * chance(7.0);
  relief = uSteep > 0.0 ? textureLod(uLight, (iUV * 255.0 + 0.5) / 256.0, 0.0) : vec4(127.0 / 255.0, 127.0 / 255.0, 0.0, 1.0);
  vShade = vec2(sunShade(relief.z, up, normalize(uLightDir)), relief.w);
  float a = iShape.y * 6.2831853;
  vec3 axU = cubeAxisU(uFace);
  vec3 t1 = normalize(axU - up * dot(axU, up));
  vec3 t2 = cross(up, t1);
  east = t1 * cos(a) + t2 * sin(a);
  north = t2 * cos(a) - t1 * sin(a);
}
`;

const WOODS_SHADE = `
// "woods": height of the trees around, in heights of this one, and the share of the ground they cover
vec2 throughWoods(vec2 woods, float y, float sunHigh) {
  float deep = max(0.0, woods.x - y);
  return mix(vec2(1.0), vec2(0.05, 0.60) + vec2(0.95, 0.40) * exp(-deep * vec2(1.5 / max(sunHigh, 0.25), 1.8)), woods.y);
}
`;

const TREE_LIGHT = `
float grain(vec2 p) { return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715)))); }
// Light sent back by leaves. "n" is the side of the crown, "leaf" that of the leaf itself, "view" goes away from the eye.
// "sunlit" & "open" are the shares of the sun & of the sky that get there: shadows & occlusion belong in them.
// "around" is the share of the sun on the plants around, which send some of it back in the shade.
vec3 litLeaves(vec3 color, vec3 n, vec3 leaf, vec3 view, vec3 up, vec3 l, float thin, float gloss, float sunlit, float open, float around) {
  vec3 beam = sunLight(up, l), sky = (skyLight(n, up, l) + beam * vec3(0.32, 0.42, 0.23) * around) * open;
  beam *= sunlit;
  float d = dot(n, l), front = max((d + 0.15) / 1.15, 0.0);
  vec3 c = color * (beam * front + sky);
  // What gets through a leaf comes out yellower, above all towards the sun.
  c += color * vec3(1.30, 1.20, 0.55) * thin * beam * (0.10 + 0.22 * max(-d, 0.0) + 0.55 * pow(max(dot(view, l), 0.0), 4.0));
  // Wax: the sun, then the sky
  vec3 h = normalize(l - view);
  float rim = pow(1.0 - max(dot(leaf, -view), 0.0), 5.0);
  c += gloss * (beam * front * 0.16 * pow(max(dot(leaf, h), 0.0), 18.0) + skyLight(reflect(view, leaf), up, l) * open * (0.03 + 0.20 * rim));
  return c;
}
vec3 litMatter(vec3 color, vec3 n, vec3 up, vec3 l, float sunlit, float open) {
  return color * (sunLight(up, l) * max(dot(n, l), 0.0) * sunlit + skyLight(n, up, l) * open);
}
`;

const PLANT_VERTEX = `
layout(location = 0) in vec3 aPos;
layout(location = 1) in vec4 aNormal; // side of the crown, share of the sky
layout(location = 2) in vec2 aUV;
layout(location = 3) in vec4 aPart; // picture, rank, tone
layout(location = 8) in vec3 aOff; // from the middle of the spray
uniform vec2 uKeep; // distance up to which nothing is left out, share left in the end
// Sprays leave one after another as the plant gets farther, and the others grow to fill the gaps. x: size of this one, y: share left
vec2 sprayAt(float away) {
  float keep = clamp(pow(uKeep.x / away, ${FEWER.toFixed(1)}), uKeep.y, 1.0);
  float left = aPart.y <= 0.0 ? 1.0 : clamp((keep * 1.06 - aPart.y / 255.0) / 0.06, 0.0, 1.0);
  return vec2(left * (pow(keep, -0.40)), keep);
}
`;

const PLACE_UNIFORMS = ["uViewProjRot", "uCenter", "uFromCam", "uFace", "uOrigin", "uStep", "uReliefScale", "uMetre", "uRange", "uGround", "uRocks", "uLightDir", "uLight", "uSteep", "uKeep", "uTime", "uSway", "uKinds", "uLeaves", "uLeafShape", "uMatColor", "uMatShape", "uMatMean", "uBall", "uShots", "uShotShape", "uLayer"];
const HEAD = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2DArray;
${LIGHT_GLSL}`;
// From afar, leaves thinner than a pixel leave a haze of partly covered ones: their edge is only sharpened from close.
const LEAF_EDGE = `
float leafEdge(float cover, vec2 px, vec2 py) {
  float small = max(0.0, 0.5 * log2(max(dot(px, px), dot(py, py))));
  return clamp((cover - 0.5) / clamp(fwidth(cover), 0.02 + 0.13 * small, 1.0) + 0.5, 0.0, 1.0);
}
float speck(vec2 p) { vec3 q = fract(vec3(p.xyx) * 0.1031); q += dot(q, q.yzx + 33.33); return fract((q.x + q.y) * q.z); }
// The same for twigs, whose pictures are mostly holes. Once their leaves are smaller than a pixel, a blurred picture would turn into
// a smooth patch: specks about as large as a pixel or two, fixed to the twig, stand for leaves & holes instead (after Wyman's
// hashed alpha). Gives how much is covered, and the tone of the speck. "size": pixels of the whole picture, or 1 for specks only.
vec2 twigEdge(float cover, vec2 uv, vec2 px, vec2 py, float size, float seed) {
  float step_ = max(length(px), length(py)), small = max(0.0, log2(step_ * size)), haze = size > 1.0 ? smoothstep(0.6, 2.4, small) : 1.0;
  float crisp = clamp((cover - 0.5) / clamp(fwidth(cover), 0.02, 1.0) + 0.5, 0.0, 1.0);
  if (haze <= 0.0) return vec2(crisp, 1.0);
  float level = log2(0.75 / step_), k = floor(level), f = level - k;
  float a = speck(floor(uv * exp2(k)) + seed), b = speck(floor(uv * exp2(k + 1.0)) + seed + 7.0), t = mix(a, b, f), m = min(f, 1.0 - f);
  // Mixed, they no longer are spread evenly between 0 & 1: this evens them out.
  t = t < 1.0 - m ? (t < m ? t * t / max(2.0 * m * (1.0 - m), 1e-4) : (t - 0.5 * m) / (1.0 - m)) : 1.0 - (1.0 - t) * (1.0 - t) / max(2.0 * m * (1.0 - m), 1e-4);
  return vec2(mix(crisp, clamp((cover * 1.08 - 0.125 - 0.75 * t) * 4.0 + 0.5, 0.0, 1.0), haze), mix(1.0, 0.70 + 0.60 * fract(t * 7.0 + a), haze));
}`;

// Light of the sun & of the sky, the same for all plants of a picture: worked out once by `skyNow` from the formulas of light.js,
// which would cost more than all the rest if each pixel of each leaf went through them.
const DAYLIGHT = `
uniform vec3 uDay[5]; // the sun, then the sky seen by a side turned to it, away from it, upwards, downwards
vec3 skyOn(vec3 n, vec3 up, vec3 l) {
  float high = dot(up, l), rise = dot(n, up), facing = dot(n, l - up * high) / sqrt(max(1.0 - high * high, 1e-4));
  return mix(uDay[2], uDay[1], 0.5 + 0.5 * clamp(facing, -1.0, 1.0)) * max(1.0 - rise * rise, 0.0) + (rise > 0.0 ? uDay[3] : uDay[4]) * rise * rise + vec3(0.0010, 0.0014, 0.0026);
}
vec3 matterIn(vec3 color, vec3 n, vec3 up, vec3 l, float sunlit, float open) { return color * (uDay[0] * max(dot(n, l), 0.0) * sunlit + skyOn(n, up, l) * open); }
`;

// ---------------- Plants, built by the shaders from the numbers of treegen.js ----------------
// Defined words: SHOT for pictures of plants, CAST for shadow maps.
const PICKS_MOST = 16; // individuals of a species, at most
const [KNOTS_W, KNOTS_H] = [2048, QUALITY === 2 ? 1280 : 1024];
const NOBODY = 0xffffffff;
const GROWN = 1.10; // heights are drawn a little too tall

const PLANT = `
#ifdef SHOT
const float uMetre = 1.0;
#endif
uniform highp usampler2D uKnots; // all the plants at hand
uniform highp usampler2D uWho; // by species & individual: where it is in uKnots, its picture, leaves & barks, their color & habits
uniform float uTime;
uniform float uSway;
uniform float uFull; // up to how many heights no twig is left out
uniform float uCast; // 1, or how many times coarser plants are in a shadow map
#ifdef SHOT
uniform uvec2 uShot;
uniform vec3 uRight, uTop, uToward;
uniform vec2 uBall; // height of the middle, radius
uniform float uShotAway;
#define iWho uShot
const vec2 iUV = vec2(0.0);
const vec3 iShape = vec3(0.5, 0.0, 0.5);
const vec4 iColor = vec4(0.0);
const vec3 foot = vec3(0.0), up = vec3(0.0, 1.0, 0.0), east = vec3(1.0, 0.0, 0.0), north = vec3(0.0, 0.0, 1.0);
float size, dist, nearEnd, broad;
void place() { size = 1.0; dist = uShotAway; nearEnd = 1e9; broad = 1.0; }
vec3 leafTone(float far, vec3 mean, float turns) { return vec3(1.0); }
float chance(float salt) { return 0.5; }
#elif defined(NEAR)
// Whole plants bring along what the table says of them: place in uKnots; first twig, how many; limbs, pieces of wood; first
// piece & habits of its bark; then its leaves & barks, their color, their habits
layout(location = 3) in uvec4 iKnots;
layout(location = 8) in uvec4 iLook;
#else
layout(location = 3) in uvec2 iWho; // species, individual
#endif
const float REACH = ${TreeGen.REACH.toFixed(2)};
uvec4 who, habits;
uvec4 knot(uint i) { i += who.x; return texelFetch(uKnots, ivec2(int(i & ${KNOTS_W - 1}u), int(i >> ${Math.log2(KNOTS_W)}u)), 0); }
float s16(uint v) { return float(int(v << 16u) >> 16) * (REACH / 32767.0); }
float s8(uint v) { return float(int(v << 24u) >> 24) / 127.0; }
float u8(uint v) { return float(v & 255u) / 255.0; }
vec3 octa(uint v) {
  vec3 n = vec3(s8(v), 0.0, s8(v >> 8u));
  n.y = 1.0 - abs(n.x) - abs(n.z);
  if (n.y < 0.0) n.xz = (1.0 - abs(n.zx)) * vec2(n.x < 0.0 ? -1.0 : 1.0, n.z < 0.0 ? -1.0 : 1.0);
  return normalize(n);
}
vec3 spun(vec4 q, vec3 v) { return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v); }
uint firstTwig, twigCount, firstKnot, firstPiece, pieceCount;
const uint FIRST_LIMB = ${TreeGen.HEAD}u;
void meet() {
#ifdef NEAR
  who = uvec4(iKnots.x, iLook.x, iLook.y, 0u);
  habits = uvec4(iLook.z, iKnots.w >> 24u, 0u, 0u);
  firstTwig = iKnots.y & 65535u; twigCount = iKnots.y >> 16u;
  firstKnot = FIRST_LIMB + (iKnots.z & 65535u); pieceCount = iKnots.z >> 16u;
  firstPiece = iKnots.w & 0xffffffu;
  return;
#else
  who = texelFetch(uWho, ivec2(int(iWho.y) * 2, int(iWho.x)), 0);
  habits = texelFetch(uWho, ivec2(int(iWho.y) * 2 + 1, int(iWho.x)), 0);
#ifdef SHOT
  uvec4 a = knot(0u), b = knot(1u);
  firstTwig = a.x; twigCount = a.y; firstKnot = a.z; firstPiece = a.w; pieceCount = b.y;
#endif
#endif
}

// No two trees grown alike look alike: some are seen in a mirror, their limbs part at other angles & are longer or shorter,
// they lean. This fades out before their picture takes over.
float own, mirror, away;
vec4 limbSpin;
vec3 limbAt;
float limbGrow;
void differ() {
  away = dist / max(size, 1e-12);
  own = 1.0 - smoothstep(0.45 * nearEnd, 0.85 * nearEnd, dist);
#ifdef SHOT
  own = 0.0;
  mirror = 1.0;
  return;
#endif
  mirror = iShape.y * 255.0 * 0.5 - floor(iShape.y * 255.0 * 0.5) > 0.25 ? -1.0 : 1.0;
  size *= ${GROWN.toFixed(2)};
}
void takeLimb(uint limb) {
  limbSpin = vec4(0.0, 0.0, 0.0, 1.0); limbAt = vec3(0.0); limbGrow = 1.0;
  if (limb == 0u || own <= 0.0) return;
  uvec4 l = knot(FIRST_LIMB + limb);
  limbAt = vec3(s16(l.x), s16(l.x >> 16u), s16(l.y));
  float free = u8(l.y >> 16u) * own;
  vec3 h = fract(float(limb) * vec3(0.61803, 0.75488, 0.56984) + iShape.y * 255.0 * vec3(0.41421, 0.73205, 0.23607) + iUV.x * vec3(911.0, 577.0, 733.0)) - 0.5;
  // The wind swings each limb at its own pace.
  float gust = 0.6 + 0.4 * sin(uTime * 0.37 + iUV.x * 60.0), beat = 6.2832 * h.x + iUV.y * 1300.0;
  vec3 turn = h * vec3(0.30, 0.60, 0.30) + uSway * gust * vec3(2.2, 1.2, 2.2) * sin(uTime * vec3(1.9, 1.3, 1.6) * (0.8 + 0.5 * h.y) + beat);
  limbSpin = normalize(vec4(turn * 0.5 * free, 1.0));
  limbGrow = 1.0 + 0.36 * free * (h.x + h.z);
}
vec3 limbed(vec3 p) { return limbAt + spun(limbSpin, p - limbAt) * limbGrow; }
// The whole tree leans & bends, then swings.
vec3 leaned(vec3 p) {
#ifndef SHOT
  vec2 lean = vec2(chance(11.0), chance(13.0)) - 0.5, bow = vec2(chance(17.0), chance(19.0)) - 0.5;
  float gust = 0.6 + 0.4 * sin(uTime * 0.37 + iUV.x * 60.0), phase = iUV.x * 900.0 + iUV.y * 1300.0;
  p.xz += own * p.y * p.y * (0.09 * lean + 0.05 * bow * sin(5.0 * p.y + 6.0 * lean.x));
  p.xz += own * uSway * gust * p.y * p.y * vec2(sin(uTime * 1.1 + phase), 0.6 * sin(uTime * 0.83 + phase * 1.7));
#endif
  return p;
}
// From the axes of the plant to those of the planet
vec3 outward(vec3 v) { return (east * (v.x * mirror) + north * v.z) * broad + up * v.y; }
vec3 sideways(vec3 v) { return east * (v.x * mirror) + north * v.z + up * v.y; }
vec3 inward(vec3 v) { return vec3(dot(v, east) * mirror, dot(v, up), dot(v, north)); }
void leave() { gl_Position = vec4(3.0, 3.0, 3.0, 1.0); }
void show(vec3 pos) {
#ifdef SHOT
  vec3 q = (pos - vec3(0.0, uBall.x, 0.0)) / uBall.y;
  gl_Position = vec4(dot(q, uRight), dot(q, uTop), -dot(q, uToward) * 0.9, 1.0);
#else
  gl_Position = uViewProjRot * vec4(pos, 1.0);
#endif
}
// Shares of the sun & of the sky at some place of the crown. "open": share of all directions that leaves leave free, "side": where these lie
vec2 throughLeaves(float open, vec3 side, vec3 l) {
  float swing = 1.25 * min(open, 1.0 - open);
  return clamp(vec2(open + swing * dot(side, l), open + 0.6 * swing * side.y), 0.0, 1.0);
}
`;

// Shadows of the scene, looked up once per corner: enough for a tree farther than some tens of metres
const FAR_SHADE = `
uniform highp sampler2DArrayShadow uNearMaps;
uniform mat4 uNearAt[${SHADOW_MAPS}];
uniform vec3 uNearSize[${SHADOW_MAPS}];
uniform vec4 uNearSun;
float sunFrom(vec3 rel) {
  int count = int(uNearSun.w), k = 0;
  vec3 at = vec3(0.5);
  float edge = 0.0;
  for (; k < count; k++) {
    at = (uNearAt[k] * vec4(rel, 1.0)).xyz;
    edge = max(abs(at.x - 0.5), abs(at.y - 0.5));
    if (edge < 0.45) break;
  }
  if (k == count) return 1.0;
  float texel = uNearSize[k].z, bias = 2.0 * texel * uNearSize[k].x / uNearSize[k].y, sum = 0.0;
  int many = dot(rel, rel) < 1200.0 * uMetre * uMetre ? 4 : 1;
  for (int i = 0; i < many; i++) sum += textureGrad(uNearMaps, vec4(at.xy + (many == 1 ? vec2(0.0) : (vec2(i & 1, i >> 1) - 0.5) * 2.6 * texel), float(k), at.z - bias), vec2(0.0), vec2(0.0));
  return mix(1.0, sum / float(many), k == count - 1 ? 1.0 - smoothstep(0.34, 0.42, edge) : 1.0);
}
// Within that many metres, each pixel looks up its shadows.
const vec2 CLOSE = vec2(${QUALITY === 2 ? "20.0, 30.0" : "9.0, 13.0"});
`;

// What all shaders of twigs share: takes twig "i" of the plant
const TWIG_PLACE = `
vec3 twigAt, twigSide; // foot, side of the crown
vec3 twigX, twigY, twigZ; // across, along, where its leaves look
float twigGrown; // how many times larger than life
float twigEdgeOn; // 0 for a twig seen from its edge
const float LEAVES_FROM = ${QUALITY === 2 ? "7.0" : "3.0"};
float twigSize, twigWide, twigFold, twigSag, twigOpen, twigTone, twigDry, twigM;
int twigKind;
bool takeTwig(uint i) {
  // Fronds are made of pieces that go together: they all stay.
  float n = float(twigCount), least = (habits.y & 128u) != 0u ? n : min(${LEAST_TWIGS}.0, 40.0 + 0.15 * n), few = clamp(${MOST_TWIGS}.0 * pow(uFull * (n < ${FEW_CARDS}.0 ? ${FARTHER.toFixed(1)} : 1.0) / (away * uCast), ${FEWER_TWIGS.toFixed(2)}), least, ${MOST_TWIGS}.0), keep = min(1.0, few / n);
  // Twigs leave one after another as the plant gets farther, and the others grow to fill the gaps.
  float left = clamp((keep * 1.06 - (float(i) + 0.5) / n) / 0.06, 0.0, 1.0), grow = pow(keep, -0.46);
  if (i >= twigCount || left <= 0.0) return false;
  uvec4 a = knot(firstTwig + i * 2u), b = knot(firstTwig + i * 2u + 1u);
  takeLimb(a.w & 4095u);
  twigKind = int((a.w >> 12u) & 3u);
  twigDry = float((a.w >> 14u) & 1u);
  twigTone = u8(a.w >> 16u);
  vec4 q = normalize(vec4(s8(a.z), s8(a.z >> 8u), s8(a.z >> 16u), s8(a.z >> 24u)));
#ifndef SHOT
  // Leaves tremble.
  q.xyz += own * uSway * 3.0 * sin(uTime * vec3(5.1, 6.3, 4.4) + float(i) * vec3(1.7, 2.3, 0.9) + iUV.x * 900.0);
  q = normalize(q);
#endif
  twigX = spun(limbSpin, spun(q, vec3(1.0, 0.0, 0.0)));
  twigY = spun(limbSpin, spun(q, vec3(0.0, 1.0, 0.0)));
  twigZ = spun(limbSpin, spun(q, vec3(0.0, 0.0, 1.0)));
  twigSide = spun(limbSpin, octa(b.x));
  twigOpen = u8(b.x >> 16u);
  twigFold = u8(b.x >> 24u) * 2.0 - 1.0;
  twigSag = u8(a.w >> 24u) * 2.0 - 1.0;
  twigWide = u8(b.y) * 4.0;
  twigSize = float(a.y >> 16u) * (0.5 / 65535.0);
  // Larger twigs are drawn back into the crown, which keeps its outline.
  twigAt = limbed(vec3(s16(a.x), s16(a.x >> 16u), s16(a.y))) - (twigY * 0.40 + twigSide * 0.25) * twigSize * (grow - 1.0);
  twigSize *= left * grow;
  twigGrown = grow;
  twigEdgeOn = 1.0;
  vec3 seenAt = foot + outward(leaned(twigAt + twigY * 0.4 * twigSize)) * size;
  twigM = length(seenAt);
#if !defined(SHOT) && !defined(CAST)
  // A twig is no sheet: seen from its edge it would be a smear of long leaves. It turns around its stem, at most until it is seen
  // from half its side; leaves right before the eye have their own places & need none of it.
  if ((habits.y & 128u) == 0u) {
    vec3 toEye = -inward(seenAt / max(twigM, 1e-20)), flat_ = toEye - twigY * dot(toEye, twigY);
    float across = length(flat_), facing = dot(twigZ, toEye), wanted = 0.72 * across;
    twigEdgeOn = smoothstep(0.02, 0.20, abs(facing));
    if (abs(facing) < wanted) {
      vec3 toward = flat_ / max(across, 1e-3) * (facing < 0.0 ? -1.0 : 1.0);
      float now = abs(facing) / max(across, 1e-3), c = 0.72, a = acos(clamp(now, 0.0, 1.0)), b = acos(c);
      // By the angle that is missing, all in the plane across the stem
      vec3 z = normalize(twigZ * sin(b) + toward * sin(max(a - b, 0.0)));
      twigZ = normalize(mix(twigZ, z, smoothstep(0.45, 0.95, twigM / (LEAVES_FROM * uMetre))));
      twigX = normalize(cross(twigY, twigZ));
    }
  }
#endif
  return true;
}
// A place of the twig, from those of its picture (x from -0.5 to 0.5, y from 0 to 1, z out of it)
vec3 onTwig(vec3 q, float bent) {
  q.z += bent * (twigFold * 0.55 * (abs(q.x) - 0.2) - twigSag * 0.45 * q.y * q.y);
  return leaned(twigAt + (twigX * (q.x * twigWide) + twigY * q.y + twigZ * q.z) * twigSize);
}
`;

const LEAF_OUT = `
out vec3 vColor;
out vec3 vRel;
out vec2 vUV;
out vec3 vCrown; // side of the crown
out vec3 vAcross, vAlong, vFace; // axes of the leaves
out vec4 vLit; // shares of the sun, of the sky, of the sun on what is around; how much each pixel looks for its shadows
out float vFade;
flat out float vEdgeOn;
flat out float vLayer;
flat out vec3 vUp;
flat out vec4 vHabits; // wax, light that gets through, how pale the lower side is, how far leaves are lost in the crown
flat out float vSeed; // of its specks
flat out float vVeil; // leaves closer than that to one another hide only a part of the sun
`;
const LEAF_IN = LEAF_OUT.replace(/\bout /g, "in ");
// Colors & light of a twig, the same for its picture & its leaves
const LEAF_LIGHT = `
void lightTwig(vec3 pos, vec3 p) {
  vec3 l = normalize(uLightDir), mine = inward(l), mean = vec3(u8(who.z), u8(who.z >> 8u), u8(who.z >> 16u));
  mean *= mean;
  vec2 lit = throughLeaves(twigOpen, twigSide, mine), woods = throughWoods(vec2(exp2((iShape.z - iShape.x) * 255.0 / 28.0), iColor.w), p.y, mine.y);
  float m = dist / uMetre, close = 1.0 - smoothstep(CLOSE.x, CLOSE.y, twigM / uMetre);
  // Shadow maps tell what others hide; from close, also what the twigs of this tree hide from each other.
  float others = uNearSun.w > 0.0 ? sunFrom(pos + l * mix(0.95, 0.10, close) * size) * mix(1.0, woods.x, 0.5) : woods.x;
  vLit = vec4(vShade.x * others * lit.x, vShade.y * woods.y * lit.y, vShade.x, uNearSun.w > 0.0 ? close : 0.0);
  vec3 tint = mix(vec3(0.84, 0.87, 0.92), vec3(1.16, 1.12, 1.03), twigTone);
  vColor = leafTone(0.0, mean, u8(who.z >> 24u)) * tint;
  if (twigDry > 0.5) vColor = vec3(0.235, 0.170, 0.100) / mean * (0.6 + 0.6 * twigTone);
  vCrown = sideways(twigSide);
  vUp = up;
  vRel = pos;
  vVeil = 0.05 * size;
  vEdgeOn = twigEdgeOn;
  vHabits = vec4(u8(habits.x), u8(habits.x >> 8u) * 2.0, u8(habits.x >> 16u) * 2.0, smoothstep(0.3, 4.5, away));
  vFade = 1.0 - smoothstep(0.90 * nearEnd, 0.97 * nearEnd, dist); // once its picture is there
}`;
const TWIG_VS = (words) => `${HEAD.replace("#version 300 es", `#version 300 es\n${words.map((w) => `#define ${w}`).join("\n")}`)}
#ifndef SHOT
${TREE_PLACE}
#endif
${PLANT}
${TWIG_PLACE}
uniform int uCorners; // 4 or 6
#if defined(CAST)
out vec2 vUV;
flat out float vLayer;
#elif defined(SHOT)
out vec3 vColor;
out vec4 vSide;
out vec2 vUV;
out float vDeep;
flat out float vLayer;
#else
${WOODS_SHADE}
${FAR_SHADE}
${LEAF_OUT}
${LEAF_LIGHT}
uniform float uLeavesM; // closer than that, twigs are made of real leaves
#endif
void main() {
  meet();
  if (who.x == ${NOBODY}u) { leave(); return; }
  place();
  differ();
  int i = gl_VertexID / uCorners, c = gl_VertexID - i * uCorners;
  if (!takeTwig(uint(i))) { leave(); return; }
  vec2 q = uCorners == 4 ? vec2(float(c & 1) - 0.5, float(c >> 1)) : vec2(float(c - (c / 3) * 3) * 0.5 - 0.5, float(c / 3));
  float bent = 1.0 - smoothstep(0.6, 1.0, dist / uMetre / ${BARK_M.toFixed(1)}); // flat from farther
  vec3 p = onTwig(vec3(q, 0.0), bent), pos = foot + outward(p) * size;
  vUV = (vec2(float(twigKind & 1), float(twigKind >> 1)) + clamp(vec2(q.x + 0.5, q.y), 0.004, 0.996)) * 0.5;
  vLayer = float((who.y >> 8u) & 255u);
  // A twig much larger than life wears the picture of a whole bough, whose leaves have about the right size.
  if (twigGrown > 1.6 + 0.8 * fract(float(i) * 0.61803)) vLayer += 64.0;
#if defined(SHOT)
  vColor = mix(vec3(0.84, 0.87, 0.92), vec3(1.16, 1.12, 1.03), twigTone);
  if (twigDry > 0.5) { vec3 mean = vec3(u8(who.z), u8(who.z >> 8u), u8(who.z >> 16u)); vColor = vec3(0.235, 0.170, 0.100) / (mean * mean) * (0.6 + 0.6 * twigTone); }
  vSide = vec4(twigSide, twigOpen);
  vDeep = dot((pos - vec3(0.0, uBall.x, 0.0)) / uBall.y, uToward) * 0.5 + 0.5;
#elif !defined(CAST)
  if (dist > nearEnd || twigM < uLeavesM * uMetre) { leave(); return; }
  lightTwig(pos, p);
  vSeed = (habits.y & 128u) != 0u ? -1.0 - float(i & 255) : float(i & 255); // below 0: pieces of a frond, which never part
  vAcross = sideways(twigX);
  vAlong = sideways(twigY);
  vFace = sideways(normalize(twigZ + bent * (twigX * (-0.9 * twigFold * sign(q.x)) + twigY * (0.8 * twigSag * q.y))));
#endif
  show(pos);
}`;

// Light sent back by a crown. "side" is where the free side of the place lies, "leaf" the side of the leaf that is seen, "lost" how
// far single leaves are lost in the whole: a mean of leaves turned everywhere then stands for them.
const CROWN_LIGHT = `${DAYLIGHT}
vec3 litCrown(vec3 color, vec3 side, vec3 leaf, vec3 view, vec3 up, vec3 l, float thin, float gloss, float sunlit, float open, float free, float around, float lost) {
  vec3 beam = uDay[0], yellow = vec3(1.22, 1.03, 0.70);
  float d = dot(leaf, l), mean = 0.36 + 0.24 * dot(side, l), glow = pow(max(dot(view, l), 0.0), 5.0);
  float front = mix(max(d, 0.0) * 0.85 + 0.10, mean, 0.25 + 0.6 * lost), back = mix(max(-d, 0.0) * 0.85 + 0.05, 0.62 - mean, 0.25 + 0.6 * lost);
  // The sky, and what the leaves around send back, greener & greener deep inside
  open *= 0.62 + 0.38 * smoothstep(0.0, 0.70, open); // what is deep in a crown is darker than its own share of the sky: its neighbors are dark too
  vec3 sky = skyOn(normalize(side + up * 0.35), up, l) * open;
  vec3 near = beam * vec3(0.22, 0.26, 0.13) * around * (0.25 + 0.75 * free) * (0.35 + 0.65 * open / max(free, 0.05));
  vec3 c = color * (beam * sunlit * front + sky + near);
  c += color * yellow * thin * (beam * sunlit * back * (0.85 + 1.7 * glow) + 0.30 * sky);
  // Wax: the sun, then the sky
  vec3 h = normalize(l - view);
  float rim = pow(1.0 - max(dot(leaf, -view), 0.0), 5.0), shine = gloss * (1.0 - 0.75 * lost);
  c += shine * (beam * sunlit * 0.30 * pow(max(dot(leaf, h), 0.0), 22.0) * step(0.0, d) + skyOn(reflect(view, leaf), up, l) * open * (0.030 + 0.09 * rim));
  return c;
}`;

const LEAF_FS = (real) => `${HEAD}
${LEAF_IN}
uniform sampler2DArray uLeaves;
uniform sampler2DArray uLeafShape;
uniform float uCut; // where pixels have several samples, almost nothing; else half
${real ? "" : "uniform sampler2DArray uBoughs;\nuniform sampler2DArray uBoughShape;"}
uniform vec3 uLightDir;
uniform float uMetre;
uniform float uTime;
${SHADOW_GLSL}${AMBIENT_GLSL}
${TREE_LIGHT}
${LEAF_EDGE}
${CROWN_LIGHT}
out vec4 outColor;
void main() {
  float fade = clamp(vFade * 1.25 - 0.25 * grain(gl_FragCoord.xy + 61.0 * fract(uTime * 7.13)), 0.0, 1.0);
  if (fade < 0.05) discard;
  vec3 view = normalize(vRel), face = normalize(vFace), across = normalize(vAcross), along = normalize(vAlong);
  float away = length(vRel) / uMetre;
  vec4 t = vec4(0.095, 0.070, 0.045, 1.0), s = vec4(0.5, 0.5, 0.0, 1.0);
  float alpha = fade * smoothstep(0.12, 0.45, away);
  ${real ? "if (vLayer >= 0.0) {" : "{"}
    ${real ? `t = texture(uLeaves, vec3(vUV, vLayer));
    s = texture(uLeafShape, vec3(vUV, vLayer));` : `vec2 gx = dFdx(vUV), gy = dFdy(vUV);
    if (vLayer < 64.0) {
      t = textureGrad(uLeaves, vec3(vUV, vLayer), gx, gy);
      s = textureGrad(uLeafShape, vec3(vUV, vLayer), gx, gy);
    } else {
      t = textureGrad(uBoughs, vec3(vUV, vLayer - 64.0), gx, gy);
      s = textureGrad(uBoughShape, vec3(vUV, vLayer - 64.0), gx, gy);
    }`}
    ${real ? `alpha *= clamp((t.a - 0.5) / max(fwidth(t.a), 0.02) + 0.5, 0.0, 1.0);` : `// Leaves of twigs seen from their edge shrink to nothing: they would be streaks.
    vec2 edge = twigEdge(t.a * (vSeed < 0.0 ? 1.0 + 0.7 * vHabits.w : 1.0) * mix(0.42, 1.0, vSeed < 0.0 ? 1.0 : vEdgeOn), vUV, gx, gy, ${LEAF_PX}.0, vSeed);
    alpha *= edge.x;
    t.rgb *= edge.y;`}
    // The samples of a pixel are always covered in the same order: a little noise that changes from picture to picture hides their pattern.
    alpha = clamp(alpha + 0.30 * (grain(gl_FragCoord.xy + 61.0 * fract(uTime * 7.13)) - 0.5) * step(alpha, 0.98), 0.0, 1.0);
    if (alpha < uCut) discard;
    t.rgb *= vColor;
  }
  float under = step(0.0, dot(face, view));
  // Seen from far enough, a twig is no sheet: its leaves look everywhere.
  vec3 leaf = normalize(face * (1.0 - 0.5 * vHabits.w) + (across * (s.x * 2.0 - 1.0) + along * (s.y * 2.0 - 1.0)) * 1.1);
  // Lower sides are paler & without wax.
  t.rgb = mix(t.rgb, mix(t.rgb, vec3(dot(t.rgb, vec3(0.3, 0.6, 0.1))), 0.22) * (1.0 + 0.55 * vHabits.z), under * step(0.01, s.z) * (1.0 - 0.75 * vHabits.w));
  if (dot(leaf, view) > 0.0) leaf = -leaf;
  float sunlit = vLit.x;
  if (vLit.w > 0.0) sunlit = mix(sunlit, vLit.z * sunReaches(vRel, normalize(uLightDir), vVeil) * mix(1.0, min(1.0, 1.6 * vLit.x / max(vLit.z, 1e-3)), 0.25), vLit.w);
  // Far enough, what twigs hide from each other is only what the tree knows of itself.
  float open = vLit.y * (vHabits.w < 1.0 ? mix(ambientOpen(vRel, vLit.y), 0.92, vHabits.w) : 0.92);
  outColor = vec4(litCrown(t.rgb, normalize(vCrown), leaf, view, vUp, normalize(uLightDir), s.z * vHabits.y, vHabits.x * (1.0 - under * (1.0 - vHabits.w)), sunlit, open, vLit.y, vLit.z, vHabits.w), alpha);
}`;

// Twigs close to the eye: every leaf is there, with its own place, turn & fold. Seen from the limit where they appear, they
// lie flat in the picture of the twig, then spread out of it.
const LEAVES_VS = `${HEAD.replace("#version 300 es", "#version 300 es\n#define NEAR")}
${TREE_PLACE}
${PLANT}
${TWIG_PLACE}
${WOODS_SHADE}
${FAR_SHADE}
${LEAF_OUT}
${LEAF_LIGHT}
layout(location = 2) in uint iTwig;
uniform highp sampler2D uTwigs;
uniform int uCorners; // of a leaf: 4 or 6
uniform float uLeavesM;
void main() {
  meet();
  if (who.x == ${NOBODY}u) { leave(); return; }
  place();
  differ();
  if (!takeTwig(iTwig) || twigM >= uLeavesM * uMetre) { leave(); return; }
  int i = gl_VertexID / uCorners, c = gl_VertexID - i * uCorners, layer = int((who.y >> 8u) & 255u), row = layer * 4 + twigKind;
  vec4 a = texelFetch(uTwigs, ivec2(i * 3, row), 0), b = texelFetch(uTwigs, ivec2(i * 3 + 1, row), 0), d = texelFetch(uTwigs, ivec2(i * 3 + 2, row), 0);
  // A twig that turns to the eye goes from one side to the other when it is seen from its edge: its leaves are gone by then.
  float shown = mix(1.0, twigEdgeOn, smoothstep(0.45, 0.95, twigM / (LEAVES_FROM * uMetre)));
  a.w *= shown; b.w *= shown;
  if (a.w <= 0.0) { leave(); return; }
  float spread = 1.0 - smoothstep(0.70, 1.0, twigM / (uLeavesM * uMetre));
  // Leaves are folded & curled right before the eye, flat a little farther.
  float folded = 1.0 - smoothstep(0.7, 1.0, twigM / (${TWIG_FOLDS_M.toFixed(2)} * uMetre));
  vec2 q = uCorners == 4 ? vec2(float(c & 1) * 2.0 - 1.0, float(c >> 1)) : vec2(float(c - (c / 3) * 3) - 1.0, float(c / 3));
  vec3 u = b.xyz, f = d.xyz, s = cross(u, f);
  bool stem = d.w >= 4.0 && d.w < 8.0;
  vec3 at = a.xyz + u * (a.w * q.y) + s * (b.w * q.x) + (stem ? vec3(0.0) : f * folded * (0.30 * b.w * abs(q.x) - 0.16 * a.w * q.y * q.y));
  if (stem) at.z += folded * b.w * (1.0 - abs(q.x));
  at.z *= spread;
  float bent = 1.0 - smoothstep(0.6, 1.0, dist / uMetre / ${BARK_M.toFixed(1)}); // flat from farther
  vec3 p = onTwig(at, bent), pos = foot + outward(p) * size;
  lightTwig(pos, p);
  vSeed = 0.0;
  vec3 n = normalize(stem ? vec3(q.x, 0.0, 0.6) : f - s * (0.45 * q.x) + u * (0.3 * q.y));
  vColor *= stem ? 1.0 : (fract(d.w) * 0.5 + 0.72) * clamp(1.0 + 2.6 * a.z, 0.62, 1.16);
  vAcross = sideways(twigX * s.x + twigY * s.y + twigZ * s.z);
  vAlong = sideways(twigX * u.x + twigY * u.y + twigZ * u.z);
  vFace = sideways(twigX * n.x + twigY * n.y + twigZ * n.z);
  int tile = int(d.w) & 3;
  vUV = (vec2(float(tile & 1), float(tile >> 1)) + clamp(vec2(0.5 + q.x * (d.w < 8.0 ? b.w / a.w : 0.5), q.y), 0.01, 0.99)) * 0.5;
  vLayer = stem ? -1.0 : float(layer);
  vHabits.w *= 1.0 - spread;
  show(pos);
}`;
const TWIG_NAMES = [...PLACE_UNIFORMS, "uKnots", "uWho", "uTwigs", "uCast", "uFull", "uCorners", "uLeavesM", "uBoughs", "uBoughShape", "uCut", "uDay"];
const twigProgram = compile(TWIG_VS(["NEAR"]), LEAF_FS(false), TWIG_NAMES);
const leavesProgram = compile(LEAVES_VS, LEAF_FS(true), TWIG_NAMES);
const twigCaster = compile(TWIG_VS(["CAST", "NEAR"]), `${HEAD}
in vec2 vUV;
flat in float vLayer;
uniform sampler2DArray uLeaves;
uniform sampler2DArray uBoughs;
void main() { if ((vLayer < 64.0 ? textureGrad(uLeaves, vec3(vUV, vLayer), dFdx(vUV), dFdy(vUV)).a : textureGrad(uBoughs, vec3(vUV, vLayer - 64.0), dFdx(vUV), dFdy(vUV)).a) < 0.36 + 0.3 * fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))))) discard; }`, TWIG_NAMES); // a wood lets flecks of sun through

// ---------------- Wood: tubes through the knots ----------------
const WOOD_VS = (words) => `${HEAD.replace("#version 300 es", `#version 300 es\n${words.map((w) => `#define ${w}`).join("\n")}`)}
#ifndef SHOT
${TREE_PLACE}
#endif
${PLANT}
uniform ivec3 uTube; // sides, rings, first piece
uniform float uThin; // thinnest branch drawn: radius in pixels
uniform float uPixels; // of the height of a plant seen from one height away
#if !defined(CAST)
out vec2 vUV;
out vec3 vNormal;
flat out vec2 vBarks;
out vec2 vMix; // share of the bark of thin branches, how dark
#if defined(SHOT)
out float vOpen, vDeep;
#else
${WOODS_SHADE}
${FAR_SHADE}
out vec3 vRel, vAlong, vAcross;
out vec3 vColor;
out vec4 vLit;
out float vFade;
flat out vec3 vUp;
out vec2 vMoss; // height above the ground, thickness (m)
#endif
#endif
uniform sampler2DArray uBarkShape;
void main() {
  meet();
  if (who.x == ${NOBODY}u) { leave(); return; }
  place();
  differ();
  int per = (uTube.x + 1) * (uTube.y + 1), k = gl_VertexID / per, c = gl_VertexID - k * per, ring = c / (uTube.x + 1), facet = c - ring * (uTube.x + 1);
  k += uTube.z;
  if (k >= int(pieceCount)) { leave(); return; }
  uint piece = knot(firstPiece + uint(k >> 2))[k & 3], at = firstKnot + (piece & 65535u);
  uvec4 a = knot(at), b = knot(at + 1u);
  vec4 roots = uintBitsToFloat(knot(3u)); // how far roots spread, how many, how high, thickness of the foot
  float t = float(ring) / float(uTube.y), ra = float(a.y >> 16u) * (0.25 / 65535.0), rb = float(b.y >> 16u) * (0.25 / 65535.0), r = mix(ra, rb, t);
  // Branches thinner than part of a pixel are not drawn.
  float wide = max(ra, rb) * uPixels / (away * uCast);
  if (wide < uThin || dist > nearEnd) { leave(); return; }
  r *= smoothstep(uThin, 1.5 * uThin, wide);
  vec3 pa = vec3(s16(a.x), s16(a.x >> 16u), s16(a.y)), pb = vec3(s16(b.x), s16(b.x >> 16u), s16(b.y)), da = octa(a.z), db = octa(b.z);
  float len = length(pb - pa), t2 = t * t, t3 = t2 * t;
  vec3 mid = pa * (2.0 * t3 - 3.0 * t2 + 1.0) + pb * (3.0 * t2 - 2.0 * t3) + (da * (t3 - 2.0 * t2 + t) + db * (t3 - t2)) * len;
  vec3 axis = normalize(mix(da, db, t)), side = normalize(mix(octa(a.z >> 16u), octa(b.z >> 16u), t));
  side = normalize(side - axis * dot(side, axis));
  vec3 other = cross(side, axis);
  float turn = 6.2831853 * float(facet) / float(uTube.x), turns = float((piece >> 16u) & 15u), along = mix(float(a.w & 65535u), float(b.w & 65535u), t) / 256.0;
  vec3 n = side * cos(turn) + other * sin(turn);
  uint limb = piece >> 20u;
  // The foot spreads into roots; trunks are never quite round.
  float girth = smoothstep(0.35, 0.8, r / max(roots.w, 1e-4)), foot01 = exp(-max(mid.y, 0.0) / max(roots.z, 1e-3)) * girth * step(0.001, roots.x);
  float bearing = atan(n.z, n.x), lobe = pow(0.5 + 0.5 * cos(roots.y * bearing + 1.4 * sin(bearing + float(who.x)) + 2.0), roots.x > 1.5 ? 5.0 : 2.0);
  float swell = 1.0 + roots.x * foot01 * (roots.x > 1.5 ? 0.12 + 1.25 * lobe : 0.25 + 0.95 * lobe) + 0.07 * girth * (sin(2.0 * bearing + 9.0 * mid.y) + 0.6 * sin(3.0 * bearing - 17.0 * mid.y + 1.0));
#if !defined(CAST) && !defined(SHOT)
  // Close to the eye, the bark itself stands out.
  if (uTube.y > 1) swell += 0.10 * (textureLod(uBarkShape, vec3(turn / 6.2831853 * turns, along, float((who.y >> 16u) & 255u)), 2.0).z - 0.6) * (1.0 - smoothstep(0.5, 1.0, dist / uMetre / ${BARK_M.toFixed(1)})) * step(0.02, r * size / uMetre);
#endif
  vec3 p = mid + n * (r * swell);
  takeLimb(limb);
  p = leaned(limbed(p));
  vec3 pos = foot + outward(p) * size;
#if !defined(CAST)
  vec3 slope = normalize(n + vec3(0.0, 1.0, 0.0) * 0.6 * roots.x * foot01 * lobe * r / max(roots.z, 1e-3) * 0.3);
  vNormal = sideways(spun(limbSpin, slope));
  vUV = vec2(turn / 6.2831853 * turns, along);
  vBarks = vec2(float((who.y >> 16u) & 255u), float(who.y >> 24u));
  uint way = habits.y & 127u; // where the second bark begins: 0 on thin branches, 1 high above the ground
  float thin = 1.0 - smoothstep(0.10, 0.34, r / max(roots.w, 1e-4)), dead = float((a.w >> 24u) & 1u), open = mix(u8(a.w >> 16u), u8(b.w >> 16u), t);
  vMix = vec2(way == 1u ? smoothstep(0.22, 0.50, mid.y + 0.10 * sin(bearing * 2.0)) : thin, way == 2u ? 1.0 - 0.80 * smoothstep(0.10, 0.0, mid.y - 0.03 * lobe) : 1.0);
  float roof = mix(1.0, 0.72 + 0.28 * n.y, 0.6);
#if defined(SHOT)
  vOpen = open * roof;
  vDeep = dot((pos - vec3(0.0, uBall.x, 0.0)) / uBall.y, uToward) * 0.5 + 0.5;
#else
  vec3 l = normalize(uLightDir), mine = inward(l);
  vec2 lit = throughLeaves(open, normalize(vec3(mid.x, 0.03, mid.z)), mine), woods = throughWoods(vec2(exp2((iShape.z - iShape.x) * 255.0 / 28.0), iColor.w), p.y, mine.y);
  float close = 1.0 - smoothstep(CLOSE.x, CLOSE.y, length(pos) / uMetre);
  float others = uNearSun.w > 0.0 ? sunFrom(pos + l * (mix(0.95, 0.10, close) + r) * size) * mix(1.0, woods.x, 0.5) : woods.x;
  vLit = vec4(vShade.x * others * lit.x, vShade.y * woods.y * lit.y * roof, vShade.x, uNearSun.w > 0.0 ? close : 0.0);
  float tone = 0.68 + 0.56 * chance(23.0);
  vColor = mix(vec3(tone), vec3(tone * 1.15, tone * 1.12, tone * 1.10), dead) * mix(vec3(1.04, 1.0, 0.95), vec3(0.96, 1.0, 1.02), chance(29.0));
  vAlong = sideways(spun(limbSpin, axis));
  vAcross = sideways(spun(limbSpin, cross(axis, n)));
  vRel = pos;
  vUp = up;
  vMoss = vec2(p.y * size, r * size) / uMetre;
  vFade = 1.0 - smoothstep(0.90 * nearEnd, 0.97 * nearEnd, dist);
#endif
#endif
  show(pos);
}`;
const WOOD_NAMES = [...PLACE_UNIFORMS, "uKnots", "uWho", "uCast", "uTube", "uPixels", "uThin", "uBarks", "uBarkShape", "uDay"];
const woodProgram = compile(WOOD_VS(["NEAR"]), `${HEAD}
in vec2 vUV;
in vec3 vNormal;
flat in vec2 vBarks;
in vec2 vMix;
in vec3 vRel, vAlong, vAcross;
in vec3 vColor;
in vec4 vLit;
in float vFade;
flat in vec3 vUp;
in vec2 vMoss;
uniform sampler2DArray uBarks;
uniform sampler2DArray uBarkShape;
uniform vec3 uLightDir;
uniform float uMetre;
uniform float uTime;
${SHADOW_GLSL}${AMBIENT_GLSL}
${TREE_LIGHT}
${DAYLIGHT}
out vec4 outColor;
void main() {
  if (grain(gl_FragCoord.xy + 61.0 * fract(uTime * 7.13)) >= vFade) discard;
  // Each bark is read only where it shows.
  vec2 gx = dFdx(vUV), gy = dFdy(vUV);
  vec3 color = vec3(0.0), s = vec3(0.0);
  if (vMix.x < 0.99) {
    vec2 far = vec2(1.0, vBarks.x == ${barkOf.barkBirch}.0 ? 0.42 : 1.0), at = vUV * far;
    color = textureGrad(uBarks, vec3(at, vBarks.x), gx * far, gy * far).rgb;
    s = textureGrad(uBarkShape, vec3(at, vBarks.x), gx * far, gy * far).xyz;
    if (vMoss.y > 0.05) {
      // Here & there, patches of another part of the same picture: its repeats no longer show.
      float patch_ = smoothstep(0.44, 0.56, textureGrad(uBarkShape, vec3(vUV * vec2(1.0, 0.137) + vColor.zx * 9.0, ${barkOf.barkTwisted}.0), gx * 0.3, gy * 0.3).z - 0.30 + 0.25 * (s.z - 0.6));
      if (patch_ > 0.0) {
        at = at * vec2(1.0, 0.83) + vec2(0.37, 0.61 + vColor.y * 3.0); far *= vec2(1.0, 0.83);
        color = mix(color, textureGrad(uBarks, vec3(at, vBarks.x), gx * far, gy * far).rgb, patch_);
        s = mix(s, textureGrad(uBarkShape, vec3(at, vBarks.x), gx * far, gy * far).xyz, patch_);
      }
    }
  }
  if (vMix.x > 0.01) {
    color = mix(color, textureGrad(uBarks, vec3(vUV, vBarks.y), gx, gy).rgb, vMix.x);
    s = mix(s, textureGrad(uBarkShape, vec3(vUV, vBarks.y), gx, gy).xyz, vMix.x);
  }
  // Right before the eye, the grain of the bark: the same picture again, much finer
  float near = (1.0 - smoothstep(3.0, 13.0, length(vRel) / uMetre)) * smoothstep(0.03, 0.10, vMoss.y);
  float rough_ = 0.0;
  if (near > 0.0) {
    vec3 grit = textureGrad(uBarkShape, vec3(vUV * vec2(3.0, 3.7), vBarks.x), gx * vec2(3.0, 3.7), gy * vec2(3.0, 3.7)).xyz;
    rough_ = near * (grit.z - textureLod(uBarkShape, vec3(vUV * vec2(3.0, 3.7), vBarks.x), 5.0).z);
    color *= clamp(1.0 + 0.9 * rough_, 0.45, 1.5);
    s.xy += near * 0.40 * (grit.xy - 0.5);
  }
  // No two trunks have the same bark: some are greyer, darker or redder.
  float greyer = fract(vColor.x * 57.31), light_ = dot(color, vec3(0.3, 0.6, 0.1));
  color = mix(color, light_ * vec3(1.10, 1.03, 0.92), (vBarks.x == ${barkOf.barkPlates}.0 ? 0.2 : 0.65) * greyer * greyer);
  color *= vColor * vMix.y;
  // Stains & patches much larger than the picture of the bark, which hide that it repeats
  float stain = 0.8, streak = 0.8;
  if (vMoss.y > 0.06) {
    stain = textureLod(uBarkShape, vec3(vUV * vec2(0.21, 0.11) + vColor.xy * 7.0, ${barkOf.barkTwisted}.0), 4.5).z; // blurred: its cells would show
    streak = textureLod(uBarkShape, vec3(vUV * vec2(0.9, 0.05) + vColor.yx * 5.0, ${barkOf.barkScales}.0), 3.5).z;
    // Lichen in pale patches, on some trees much more than on others
    float patches = textureLod(uBarkShape, vec3(vUV * vec2(1.0, 0.71) + vColor.zy * 11.0, ${barkOf.barkTwisted}.0), 3.0).z - 0.80 + 0.5 * (s.z - 0.8) + 0.4 * rough_;
    color = mix(color, color * vec3(1.15, 1.25, 1.10) + vec3(0.040, 0.045, 0.034), 0.45 * smoothstep(0.03, 0.10, patches - 0.115 + 0.14 * (fract(vColor.x * 131.7) - 0.75)) * smoothstep(0.06, 0.20, vMoss.y));
  }
  color *= mix(vec3(0.58, 0.56, 0.52), vec3(1.24, 1.22, 1.20), clamp(0.5 + 2.6 * (stain - 0.80) + 1.7 * (streak - 0.80), 0.0, 1.0));
  vec3 smooth_ = normalize(vNormal), n = normalize(smooth_ + (normalize(vAcross) * (s.x * 2.0 - 1.0) + normalize(vAlong) * (s.y * 2.0 - 1.0)) * 0.9), l = normalize(uLightDir);
  // Moss on the foot & on what looks up, in the damp of the woods; soil at the very bottom
  float damp = 1.0 - vLit.y / max(vLit.z, 0.05), moss = smoothstep(0.55, 0.95, 0.55 * exp(-vMoss.x / 1.1) + 0.45 * max(dot(smooth_, vUp), 0.0) + 0.35 * damp + 0.35 * (s.z - 0.5) + 2.2 * (stain - 0.84) + 0.9 * rough_ - 0.16 + 0.30 * (fract(vColor.z * 83.1) - 0.5)) * smoothstep(0.03, 0.10, vMoss.y);
  color = mix(color, vec3(0.085, 0.115, 0.035) * (0.45 + 0.65 * s.z) * clamp(1.0 + 1.2 * rough_, 0.4, 1.6), 0.70 * moss);
  color *= mix(0.55, 1.0, smoothstep(-0.05, 0.35, vMoss.x));
  float sunlit = vLit.x;
  if (vLit.w > 0.0) sunlit = mix(sunlit, vLit.z * sunReaches(vRel, smooth_), vLit.w);
  float open = vLit.y * ambientOpen(vRel, vLit.y);
  // In a wood, light comes down through gaps on one side or another: trunks are never lit evenly all around.
  float gap = 0.5 + 0.5 * dot(smooth_, normalize(vec3(sin(vColor.x * 90.0), 0.3, cos(vColor.x * 90.0))));
  open *= mix(1.0, 0.42 + 0.75 * gap * gap, damp);
  color *= matterIn(vec3(1.0), n, vUp, l, sunlit * mix(0.6, 1.0, s.z), open * s.z) + uDay[0] * vec3(0.075, 0.085, 0.05) * vLit.z * (0.12 + 0.88 * open) * s.z;
  outColor = vec4(color, 1.0);
}`, WOOD_NAMES);
const woodCaster = compile(WOOD_VS(["CAST", "NEAR"]), `${HEAD}
void main() {}`, WOOD_NAMES);

// ---------------- Pictures of plants, from all around & three heights ----------------
const SHOT_PX = QUALITY === 2 ? 80 : 56;
const SHOT_TURNS = 12;
const SHOT_TILTS = [6, 38, 74];
const SHOT_LAYERS = QUALITY === 2 ? 78 : 64;
const PACK_SIDE = `
vec2 packed(vec3 n) {
  n /= abs(n.x) + abs(n.y) + abs(n.z);
  if (n.y < 0.0) n.xz = (1.0 - abs(n.zx)) * vec2(n.x < 0.0 ? -1.0 : 1.0, n.z < 0.0 ? -1.0 : 1.0);
  return n.xz * 0.5 + 0.5;
}`;
const SHOT_NAMES = ["uShot", "uRight", "uTop", "uToward", "uBall", "uShotAway", "uKnots", "uWho", "uCast", "uFull", "uCorners", "uTube", "uPixels", "uThin", "uLeaves", "uBoughs", "uBarks", "uBarkShape"];
const twigPainter = compile(TWIG_VS(["SHOT"]), `${HEAD}
in vec3 vColor;
in vec4 vSide;
in vec2 vUV;
in float vDeep;
flat in float vLayer;
uniform sampler2DArray uLeaves;
uniform sampler2DArray uBoughs;
layout(location = 0) out vec4 outColor;
layout(location = 1) out vec4 outShape;
${PACK_SIDE}
void main() {
  vec2 gx = dFdx(vUV), gy = dFdy(vUV);
  vec4 t = vLayer < 64.0 ? textureGrad(uLeaves, vec3(vUV, vLayer), gx, gy) : textureGrad(uBoughs, vec3(vUV, vLayer - 64.0), gx, gy);
  // Far smaller than their picture: each pixel is a leaf or a hole, by chance.
  float small = clamp(log2(max(length(gx), length(gy)) * ${LEAF_PX}.0), 0.0, 1.0), by = fract(52.9829189 * fract(dot(gl_FragCoord.xy + vDeep * 97.0, vec2(0.06711056, 0.00583715))));
  if (t.a < mix(0.42, 0.10 + 0.84 * by, small)) discard;
  outColor = vec4(min(t.rgb * vColor * mix(1.0, 0.75 + 0.5 * fract(by * 7.0), small), 1.0), 1.0);
  outShape = vec4(packed(vSide.xyz), vSide.w, vDeep);
}`, SHOT_NAMES);
const woodPainter = compile(WOOD_VS(["SHOT"]), `${HEAD}
in vec2 vUV;
in vec3 vNormal;
flat in vec2 vBarks;
in vec2 vMix;
in float vOpen, vDeep;
uniform sampler2DArray uBarks;
layout(location = 0) out vec4 outColor;
layout(location = 1) out vec4 outShape;
${PACK_SIDE}
void main() {
  outColor = vec4(mix(texture(uBarks, vec3(vUV, vBarks.x)).rgb, texture(uBarks, vec3(vUV, vBarks.y)).rgb, vMix.x) * vMix.y, 1.0);
  outShape = vec4(packed(normalize(vNormal)), vOpen, vDeep);
}`, SHOT_NAMES);

const FRAMES = `
vec4 framesOf(vec3 own, float wobble) { // columns of the two closest pictures, row, share of the second
  float turn = atan(own.z, own.x) / 6.2831853 * ${SHOT_TURNS}.0, first = floor(turn), tilt = degrees(asin(clamp(own.y, -1.0, 1.0))) + wobble;
  return vec4(mod(first, ${SHOT_TURNS}.0), mod(first + 1.0, ${SHOT_TURNS}.0), tilt < 22.0 ? 0.0 : tilt < 56.0 ? 1.0 : 2.0, turn - first);
}`;
const shotProgram = compile(`${HEAD}
layout(location = 0) in vec2 aCorner;
${TREE_PLACE}
${PLANT}
${FRAMES}
${WOODS_SHADE}
${FAR_SHADE}
out vec2 vCorner;
out vec3 vRel;
flat out vec4 vTurns; // cosine & sine of the turn of the two closest pictures
flat out vec4 vFrames;
flat out vec4 vTilt; // sine, cosine, layer, radius of the ball
flat out vec3 vColor, vSun, vView, vUp; // colors, then directions in the axes of the plant
flat out vec4 vWoods; // height & share of the woods, share of the sun low & high
flat out vec4 vHabits;
flat out float vFade;
flat out vec3 vCrown; // of a plant that is not grown yet: half-width, foot of the crown, seed
void main() {
  meet();
  place();
  differ();
  own = 0.0;
  bool absent = who.x == ${NOBODY}u, unseen = (who.y & 255u) == 255u;
  float ball = uintBitsToFloat(habits.z);
  // Nothing to draw where the whole plant stands
  vFade = absent ? 1.0 : smoothstep(0.84 * nearEnd, 0.90 * nearEnd, dist);
  if (vFade <= 0.0 || size <= 0.0) { leave(); return; }
  vec3 mid = foot + up * (0.5 * size), toward = -normalize(mid), mine = inward(toward);
  vec3 flatSide = normalize(vec3(mine.z, 0.0, -mine.x) + 1e-6), top = cross(mine, flatSide);
  vec3 pos = mid + outward(flatSide * aCorner.x + top * aCorner.y) * ball * size;
  vFrames = framesOf(mine, 12.0 * (chance(9.0) - 0.5));
  float first = vFrames.x;
  vec2 a = vec2(first, first + 1.0) * 6.2831853 / ${SHOT_TURNS}.0;
  vTurns = vec4(cos(a.x), sin(a.x), cos(a.y), sin(a.y));
  float e = radians(vFrames.z < 0.5 ? ${SHOT_TILTS[0]}.0 : vFrames.z < 1.5 ? ${SHOT_TILTS[1]}.0 : ${SHOT_TILTS[2]}.0);
  vTilt = vec4(sin(e), cos(e), unseen ? -1.0 : float(who.y & 255u), ball);
  // Each tree goes from a picture to the next at its own time.
  vFrames.w = smoothstep(0.0, 1.0, clamp((vFrames.w - 0.5) * 2.5 + 0.5 + 0.8 * (chance(31.0) - 0.5), 0.0, 1.0));
  vec3 l = normalize(uLightDir), mean = vec3(u8(who.z), u8(who.z >> 8u), u8(who.z >> 16u));
  mean *= mean;
  vSun = inward(l);
  vView = -mine;
  vUp = up;
  // Shadow of the others, low & high in the crown
  vWoods = vec4(exp2((iShape.z - iShape.x) * 255.0 / 28.0), iColor.w, vShade.x * (uNearSun.w > 0.0 ? sunFrom(foot + (l * 0.95 + up * 0.30) * size) : 1.0), vShade.x * (uNearSun.w > 0.0 ? sunFrom(foot + (l * 0.95 + up * 0.85) * size) : 1.0));
  vHabits = vec4(u8(habits.x), u8(habits.x >> 8u) * 2.0, 0.0, 0.0);
  vCorner = aCorner;
  vRel = pos;
  // Farther & farther, they take the color that the ground gives to woods, a little lighter as their own shade darkens them.
  float far = smoothstep(0.12, 0.65, dist / uRange.z);
  vColor = leafTone(far, mean, u8(who.z >> 24u)) * mix(1.0, 1.45, far);
  if (unseen) vColor *= mean;
  vCrown = vec3(u8(habits.y >> 8u), u8(habits.y >> 16u), chance(37.0));
  show(pos);
}`, `${HEAD}
in vec2 vCorner;
in vec3 vRel;
flat in vec4 vTurns, vFrames, vTilt, vWoods, vHabits;
flat in vec3 vColor, vSun, vView, vUp, vCrown;
flat in float vFade;
flat in vec2 vShade;
uniform vec3 uLightDir;
uniform sampler2DArray uShots;
uniform sampler2DArray uShotShape;
uniform float uCut;
uniform float uTime;
${WOODS_SHADE}
${SHADOW_GLSL}${AMBIENT_GLSL}
${TREE_LIGHT}
${LEAF_EDGE}
${CROWN_LIGHT}
vec2 throughLeaves(float open, vec3 side, vec3 l) {
  float swing = 1.25 * min(open, 1.0 - open);
  return clamp(vec2(open + swing * dot(side, l), open + 0.6 * swing * side.y), 0.0, 1.0);
}
out vec4 outColor;
void main() {
  float fade = clamp(vFade * 1.25 - 0.25 * grain(gl_FragCoord.xy + 61.0 * fract(uTime * 7.13)), 0.0, 1.0);
  if (fade < 0.05) discard;
  vec4 t = vec4(0.0), s = vec4(0.0);
  float alpha;
  if (vTilt.z < 0.0) {
    // Not grown yet: a ball of leaves of about its shape
    vec2 q = vCorner * vTilt.w, c = vec2(q.x / max(vCrown.x, 0.04), (q.y + 0.5 - mix(vCrown.y, 1.0, 0.5)) / (0.5 - 0.5 * vCrown.y));
    float a = atan(c.y, c.x), r = length(c) * (1.0 + 0.10 * sin(a * 5.0 + vCrown.z * 40.0) + 0.07 * sin(a * 11.0 + vCrown.z * 90.0));
    float trunk = step(abs(q.x), 0.012) * step(-0.5, q.y) * step(q.y, 0.2);
    vec2 edge = twigEdge(0.9 * smoothstep(1.25, 0.65, r), q + vCrown.z, dFdx(q), dFdy(q), 1.0, vCrown.z * 50.0);
    alpha = fade * max(edge.x, trunk);
    t = edge.x > 0.3 ? vec4(vec3(edge.y), 1.0) : vec4(0.12, 0.09, 0.065, 0.0) / vec4(max(vColor, 0.01), 1.0);
    s = vec4(c * 0.35 + 0.5, 0.45 + 0.25 * c.y, 0.75);
    s.y = 0.5;
  } else {
    vec2 grid = vec2(${SHOT_TURNS}.0, ${SHOT_TILTS.length}.0), inside = clamp(vCorner * 0.5 + 0.5, 0.01, 0.99);
    vec2 dx = dFdx(vCorner) * 0.5 / grid, dy = dFdy(vCorner) * 0.5 / grid;
    vec3 one = vec3((vec2(vFrames.x, vFrames.z) + inside) / grid, vTilt.z), two = vec3((vec2(vFrames.y, vFrames.z) + inside) / grid, vTilt.z);
    float share = vFrames.w;
    if (share < 1.0) t = textureGrad(uShots, one, dx, dy);
    if (share > 0.0) t = mix(t, textureGrad(uShots, two, dx, dy), share);
    // Leaves are smaller than its pixels: they are told by specks, like on twigs.
    vec2 edge = twigEdge(t.a, vCorner * 0.5 + 0.5 + vCrown.z, dFdx(vCorner) * 0.5, dFdy(vCorner) * 0.5, 1.0, vCrown.z * 50.0);
    alpha = fade * edge.x;
    t.rgb *= edge.y;
    if (alpha < uCut) discard;
    if (share < 1.0) s = textureGrad(uShotShape, one, dx, dy);
    if (share > 0.0) s = mix(s, textureGrad(uShotShape, two, dx, dy), share);
  }
  if (alpha < uCut) discard;
  // Side & place of what is seen, in the axes of the plant
  vec3 n = vec3(s.x * 2.0 - 1.0, 0.0, s.y * 2.0 - 1.0);
  n.y = 1.0 - abs(n.x) - abs(n.z);
  if (n.y < 0.0) n.xz = (1.0 - abs(n.zx)) * vec2(n.x < 0.0 ? -1.0 : 1.0, n.z < 0.0 ? -1.0 : 1.0);
  n = normalize(n);
  vec2 turn = normalize(mix(vTurns.xy, vTurns.zw, vFrames.w));
  vec3 toward = vec3(turn.x * vTilt.y, vTilt.x, turn.y * vTilt.y), right = vec3(turn.y, 0.0, -turn.x), top = cross(toward, right);
  vec3 p = vec3(0.0, 0.5, 0.0) + vTilt.w * (right * vCorner.x + top * vCorner.y + toward * (s.w * 2.0 - 1.0));
  vec2 woods = throughWoods(vWoods.xy, p.y, vSun.y), lit = throughLeaves(s.z, n, vSun);
  float sunlit = mix(vWoods.z, vWoods.w, clamp((p.y - 0.30) / 0.55, 0.0, 1.0)) * lit.x * (uNearSun.w > 0.0 ? mix(1.0, woods.x, 0.5) : woods.x), open = vShade.y * woods.y * lit.y;
  float free = open;
  open *= 0.92;
  float leafy = smoothstep(-0.02, 0.10, (t.g - t.r) / max(t.g, 0.001) + step(vTilt.z, -0.5));
  vec3 up = vec3(0.0, 1.0, 0.0), matter = mix(vec3(1.0), vColor, leafy) * t.rgb * 0.83;
  vec3 crown = litCrown(matter, n, n, vView, up, vSun, 0.55 * vHabits.y, 0.4 * vHabits.x, sunlit, open, free, vShade.x, 1.0);
  vec3 wood = matterIn(matter, n, up, vSun, sunlit, open) + matter * uDay[0] * vec3(0.09, 0.10, 0.06) * vShade.x * (0.3 + 0.7 * open);
  outColor = vec4(mix(wood, crown, leafy), alpha);
}`, [...PLACE_UNIFORMS, "uKnots", "uWho", "uCast", "uCut", "uDay"]);

// The picture of a plant as the sun sees it, a little behind its middle: the lit side of a crown stays lit.
const shotCaster = compile(`${HEAD}
layout(location = 0) in vec2 aCorner;
${TREE_PLACE}
${PLANT}
${FRAMES}
out vec2 vCorner;
flat out vec3 vFrame;
void main() {
  meet();
  if (who.x == ${NOBODY}u || (who.y & 255u) == 255u) { leave(); return; }
  place();
  differ();
  vec3 l = normalize(uLightDir), mine = inward(l), flatSide = normalize(vec3(mine.z, 0.0, -mine.x) + 1e-6), top = cross(mine, flatSide);
  vec3 pos = foot + up * (0.5 * size) + (outward(flatSide * aCorner.x + top * aCorner.y) - l * 0.35) * uintBitsToFloat(habits.z) * size;
  vec4 f = framesOf(mine, 0.0);
  vFrame = vec3(f.w < 0.5 ? f.x : f.y, f.z, float(who.y & 255u));
  vCorner = aCorner;
  show(pos);
}`, `${HEAD}
in vec2 vCorner;
flat in vec3 vFrame;
uniform sampler2DArray uShots;
void main() {
  vec2 grid = vec2(${SHOT_TURNS}.0, ${SHOT_TILTS.length}.0), inside = clamp(vCorner * 0.5 + 0.5, 0.01, 0.99);
  if (textureGrad(uShots, vec3((vFrame.xy + inside) / grid, vFrame.z), dFdx(vCorner) * 0.5 / grid, dFdy(vCorner) * 0.5 / grid).a < 0.4) discard;
}`, [...PLACE_UNIFORMS, "uKnots", "uWho", "uCast"]);

// Leaves & stems of a twig, drawn into its picture
const partPainter = compile(`${HEAD}
uniform highp sampler2D uTwigs;
uniform ivec2 uRow; // of the twig, which quarter of the picture
uniform float uLayer;
out vec2 vUV;
flat out vec4 vPart; // picture, tone
out vec3 vAcross, vAlong, vFace;
void main() {
  int i = gl_VertexID / 6, c = gl_VertexID - i * 6;
  vec4 a = texelFetch(uTwigs, ivec2(i * 3, uRow.x), 0), b = texelFetch(uTwigs, ivec2(i * 3 + 1, uRow.x), 0), d = texelFetch(uTwigs, ivec2(i * 3 + 2, uRow.x), 0);
  if (a.w <= 0.0) { gl_Position = vec4(3.0); return; }
  vec2 q = vec2(float(c - (c / 3) * 3) - 1.0, float(c / 3));
  vec3 u = b.xyz, f = d.xyz, s = cross(u, f);
  bool stem = d.w >= 4.0 && d.w < 8.0;
  vec3 at = a.xyz + u * (a.w * q.y) + s * (max(b.w, stem ? 0.004 : 0.0) * q.x) + (stem ? vec3(0.0) : f * (0.30 * b.w * abs(q.x) - 0.16 * a.w * q.y * q.y));
  int tile = int(d.w) & 3;
  vUV = (vec2(float(tile & 1), float(tile >> 1)) + clamp(vec2(0.5 + q.x * (d.w < 8.0 ? b.w / a.w : 0.5), q.y), 0.01, 0.99)) * 0.5;
  // What lies deeper in the twig is in the shade of the rest.
  vPart = vec4(stem ? -1.0 : uLayer, (fract(d.w) * 0.5 + 0.72) * clamp(1.0 + 2.6 * at.z, 0.62, 1.16), 0.0, 0.0);
  vAcross = s; vAlong = u; vFace = normalize(stem ? vec3(q.x, 0.0, 0.6) : f - s * (0.45 * q.x) + u * (0.3 * q.y));
  vec2 quarter = vec2(float(uRow.y & 1), float(uRow.y >> 1));
  // The edges of the quarters stay empty.
  vec2 place = quarter + clamp(vec2(at.x + 0.5, at.y), 0.012, 0.988);
  gl_Position = vec4(place - 1.0, -at.z * 0.8, 1.0);
}`, `${HEAD}
in vec2 vUV;
flat in vec4 vPart;
in vec3 vAcross, vAlong, vFace;
uniform sampler2DArray uLeaves;
uniform sampler2DArray uLeafShape;
layout(location = 0) out vec4 outColor;
layout(location = 1) out vec4 outShape;
void main() {
  vec4 t = vec4(0.095, 0.070, 0.045, 1.0), s = vec4(0.5, 0.5, 0.0, 1.0);
  if (vPart.x >= 0.0) {
    t = texture(uLeaves, vec3(vUV, vPart.x));
    if (t.a < 0.5) discard;
    s = texture(uLeafShape, vec3(vUV, vPart.x));
    t.rgb *= vPart.y;
  }
  vec3 n = normalize(normalize(vFace) + (vAcross * (s.x * 2.0 - 1.0) + vAlong * (s.y * 2.0 - 1.0)) * 0.9);
  outColor = vec4(min(t.rgb, 1.0), 1.0);
  outShape = vec4(clamp(n.xy / max(n.z, 0.35) * 0.5 / 0.9 + 0.5, 0.0, 1.0), s.z, 1.0);
}`, ["uTwigs", "uRow", "uLayer", "uLeaves", "uLeafShape"]);

// A bough: pictures of twigs along a stem, those above over those below
const boughPainter = compile(`${HEAD}
uniform vec4 uPart; // foot, turn, length
uniform vec3 uWhere; // which twig, quarter of the picture, depth
out vec2 vUV;
flat out vec2 vTurn;
void main() {
  vec2 q = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1)), k = vec2(sin(uPart.z), cos(uPart.z));
  vec2 at = uPart.xy + ((q.x - 0.5) * vec2(k.y, -k.x) + q.y * k) * uPart.w;
  float tile = mod(uWhere.x, 4.0);
  vUV = (vec2(mod(tile, 2.0), floor(tile / 2.0)) + clamp(q, 0.004, 0.996)) * 0.5;
  vTurn = k;
  gl_Position = vec4(vec2(mod(uWhere.y, 2.0), floor(uWhere.y / 2.0)) + clamp(at, 0.0, 1.0) - 1.0, uWhere.z, 1.0); // edges of the quarters may squeeze a twig a little
}`, `${HEAD}
in vec2 vUV;
flat in vec2 vTurn;
uniform sampler2DArray uLeaves;
uniform sampler2DArray uLeafShape;
uniform vec3 uWhere;
uniform float uLayer;
layout(location = 0) out vec4 outColor;
layout(location = 1) out vec4 outShape;
void main() {
  vec4 t = texture(uLeaves, vec3(vUV, uLayer)), s = texture(uLeafShape, vec3(vUV, uLayer));
  if (t.a < 0.50) discard;
  vec2 slope = s.xy * 2.0 - 1.0;
  outColor = vec4(min(t.rgb * (1.0 - 0.35 * uWhere.z), 1.0), 1.0);
  outShape = vec4(clamp((slope.x * vec2(vTurn.y, -vTurn.x) + slope.y * vTurn) * 0.5 + 0.5, 0.0, 1.0), s.z, 1.0);
}`, ["uPart", "uWhere", "uLeaves", "uLeafShape", "uLayer"]);

// ---------------- Grass, stones ----------------
// Grass follows the slope of the ground, whose color it takes: patches 1.15 m in radius that overlap
const grassProgram = compile(`${HEAD}
${PLANT_VERTEX}
${TREE_PLACE}
uniform float uTime;
out vec3 vColor;
out vec3 vRel;
out vec2 vUV;
flat out float vLayer;
flat out vec3 vUp;
flat out vec3 vSide;
flat out vec3 vPetal;
out float vOpen;
void main() {
  place();
  vec2 spray = sprayAt(dist / uMetre);
  float shrink = 1.0 - smoothstep(0.55 * uRange.z, uRange.z, dist);
  vec3 p = aPos;
  p.xz += aOff.xz * ${OFFSET_MAX.toFixed(1)} * (spray.x - 1.0);
  p.y *= min(spray.x, 1.0) * shrink;
  float t = max(p.y, 0.0);
  // Gusts run over the meadow
  vec2 field = (iUV * uStep / uMetre + p.xz * 1.5) * 0.25;
  float gust = sin(uTime * 1.6 + field.x + 0.5 * sin(field.y * 0.7 + uTime * 0.4));
  p.xz += t * t * (0.10 * gust + 0.03 * sin(uTime * 5.3 + field.y * 9.0 + aPart.z)) * vec2(1.0, 0.5);
  vec3 across = (east * p.x + north * p.z) * uMetre * 1.15;
  vec3 axU = cubeAxisU(uFace), axV = cubeAxisV(uFace), flatU = normalize(axU - up * dot(axU, up)), flatV = normalize(axV - up * dot(axV, up));
  vec2 tilt = (relief.xy * 255.0 - 127.0) / 127.0;
  tilt = clamp(tilt / sqrt(max(1.0 - dot(tilt, tilt), 0.02)) * uSteep * 0.7854, -1.5, 1.5);
  vec3 pos = foot + across + up * (dot(across, flatU) * tilt.x + dot(across, flatV) * tilt.y + p.y * size * 0.8);
  vSide = normalize(up - flatU * tilt.x - flatV * tilt.y);
  float tone = aPart.z / 255.0;
  // Dark between the stalks, light & drier at the tips
  vColor = groundTone() * mix(vec3(0.9), mix(vec3(1.05, 1.12, 0.85), vec3(1.55, 1.40, 1.10), tone), t);
  vPetal = pow(iColor.rgb, vec3(2.2));
  vOpen = mix(1.0, aNormal.w, shrink);
  vLayer = aPart.x;
  vUV = aUV;
  vRel = pos;
  vUp = up;
  gl_Position = uViewProjRot * vec4(pos, 1.0);
}`, `${HEAD}
in vec3 vColor;
in vec3 vRel;
in vec2 vUV;
flat in float vLayer;
flat in vec3 vUp;
flat in vec3 vSide;
flat in vec3 vPetal;
in float vOpen;
flat in vec2 vShade;
uniform sampler2DArray uLeaves;
uniform sampler2DArray uLeafShape;
uniform vec3 uLightDir;
${SHADOW_GLSL}${AMBIENT_GLSL}
${TREE_LIGHT}
${LEAF_EDGE}
out vec4 outColor;
void main() {
  vec4 t = texture(uLeaves, vec3(vUV, vLayer));
  float alpha = leafEdge(t.a, dFdx(vUV) * ${LEAF_PX}.0, dFdy(vUV) * ${LEAF_PX}.0);
  if (alpha < 0.05) discard;
  vec3 s = texture(uLeafShape, vec3(vUV, vLayer)).xyz, view = normalize(vRel), l = normalize(uLightDir);
  vec3 px = dFdx(vRel), side = normalize(px - vSide * dot(px, vSide));
  vec3 n = normalize(vSide + side * (s.x * 2.0 - 1.0) * 0.7);
  vec3 color = vColor * t.rgb / vec3(0.25, 0.25, 0.17);
  if (vLayer > ${layerOf.bloom}.0 - 0.5) {
    float petal = smoothstep(0.35, 0.10, (max(t.r, t.g) - t.b) / max(t.g, 0.01));
    color = mix(t.rgb, t.rgb * vPetal, petal);
  }
  float sunlit = min(vShade.x, sunReaches(vRel, vSide)) * mix(0.35, 1.0, vOpen), open = vShade.y * vOpen;
  open *= ambientOpen(vRel, open);
  outColor = vec4(litLeaves(color, n, n, view, vUp, l, 0.5 * s.z, 0.15, sunlit, open, 0.7 * vShade.x), alpha);
}`, PLACE_UNIFORMS);

const STONE_VS = `${HEAD}
${PLANT_VERTEX}
${TREE_PLACE}
uniform highp usampler2D uKinds;
out vec3 vAt; // place on the stone, in repeats of the texture of its rock (9.5 m)
out vec3 vSide; // its side, in its own axes
out vec3 vRel;
flat out vec3 vUp, vEast, vNorth, vColor, vSoil;
flat out int vKind;
out float vOpen;
out float vHigh;
out float vFade;
void main() {
  place();
  vec3 p = aPos * vec3(broad, 1.0, 1.0);
  vec3 pos = foot + (east * p.x + north * p.z + up * p.y) * size;
  vSide = aNormal.xyz;
  vOpen = aNormal.w;
  vHigh = p.y;
  vColor = stoneTone();
  vSoil = groundTone();
  vAt = p * size / (uMetre * 9.5) + iShape.xyx * 7.0;
  // Boulders carried here look like those of solid rock, not like the gravel around them.
  vKind = int(texelFetch(uKinds, ivec2(min(iUV, 0.9999) * vec2(textureSize(uKinds, 0))), 0).r);
  if (vKind >= 43) vKind = 36;
  vRel = pos;
  vUp = up; vEast = east; vNorth = north;
  vFade = 1.0 - smoothstep(0.9 * nearEnd, nearEnd, dist); // once its picture is there
  gl_Position = uViewProjRot * vec4(pos, 1.0);
}`;
const stoneProgram = compile(STONE_VS, `${HEAD}
in vec3 vAt;
in vec3 vSide;
in vec3 vRel;
flat in vec3 vUp, vEast, vNorth, vColor, vSoil;
flat in int vKind;
in float vOpen;
in float vHigh;
in float vFade;
flat in vec2 vShade;
uniform sampler2DArray uMatColor;
uniform sampler2DArray uMatShape;
uniform vec3 uMatMean[${MATERIAL_COUNT}];
uniform vec3 uLightDir;
${SHADOW_GLSL}${AMBIENT_GLSL}
${TREE_LIGHT}
out vec4 outColor;
void main() {
  if (grain(gl_FragCoord.xy) >= vFade) discard;
  // The matter of their rock, laid on each side
  vec3 n = normalize(vSide), w = pow(abs(n), vec3(5.0)), tone = vec3(0.0), bump = vec3(0.0);
  w /= w.x + w.y + w.z;
  float hollow = 0.0;
  for (int k = 0; k < 3; k++) {
    if (w[k] < 0.03) continue;
    vec3 at = vec3(k == 0 ? vAt.zy : k == 1 ? vAt.xz : vAt.xy, float(vKind)), dx = dFdx(vAt), dy = dFdy(vAt);
    vec2 gx = k == 0 ? dx.zy : k == 1 ? dx.xz : dx.xy, gy = k == 0 ? dy.zy : k == 1 ? dy.xz : dy.xy;
    vec3 s = textureGrad(uMatShape, at, gx, gy).xyz;
    vec2 slope = s.xy * 2.0 - 1.0;
    tone += textureGrad(uMatColor, at, gx, gy).rgb * w[k];
    bump += (k == 0 ? vec3(0.0, slope.y, slope.x) : k == 1 ? vec3(slope.x, 0.0, slope.y) : vec3(slope, 0.0)) * w[k];
    hollow += s.z * w[k];
  }
  n = normalize(n - bump * 0.8);
  vec3 side = vEast * n.x + vNorth * n.z + vUp * n.y;
  float rough = tone.g / uMatMean[vKind].g;
  vec3 color = vColor * tone / uMatMean[vKind];
  // Soil & moss at its foot, lichens on its top
  color = mix(color, vSoil * 0.7, 0.75 * smoothstep(0.16, 0.0, vHigh + 0.07 * (rough - 1.0)));
  color = mix(color, vec3(0.115, 0.125, 0.075), 0.35 * smoothstep(0.35, 0.95, n.y) * smoothstep(0.95, 1.2, rough));
  float sunlit = min(vShade.x, sunReaches(vRel, side)) * smoothstep(0.0, 0.10, vHigh + 0.04), open = vShade.y * vOpen * mix(1.0, hollow, 0.7);
  open *= ambientOpen(vRel, open);
  outColor = vec4(litMatter(color, side, vUp, normalize(uLightDir), sunlit, open), 1.0);
}`, PLACE_UNIFORMS);


// Pictures of stones, from all around & three heights
const STONE_PX = QUALITY === 2 ? 144 : 96;
const STONE_TURNS = 8;
const PICTURED = GRASS; // grass & flowers are too small to be seen from afar
const stonePainter = compile(`${HEAD}
${PLANT_VERTEX}
uniform vec3 uRight, uTop, uToward;
uniform vec2 uBall; // height of the middle, radius
out vec4 vSide;
out float vDeep;
void main() {
  vec2 spray = sprayAt(4.0);
  vec3 off = aOff * ${OFFSET_MAX.toFixed(1)}, q = aPos + off * (spray.x - 1.0) - aNormal.xyz * length(off) * 0.55 * max(spray.x - 1.0, 0.0);
  vec3 p = (q - vec3(0.0, uBall.x, 0.0)) / uBall.y;
  vSide = aNormal;
  vDeep = dot(p, uToward) * 0.5 + 0.5;
  gl_Position = vec4(dot(p, uRight), dot(p, uTop), -dot(p, uToward) * 0.9, 1.0);
}`, `${HEAD}
in vec4 vSide;
in float vDeep;
layout(location = 0) out vec4 outColor;
layout(location = 1) out vec4 outShape;
void main() {
  vec4 t = vec4(0.5, 0.5, 0.5, 1.0);
  vec3 n = normalize(vSide.xyz);
  n /= abs(n.x) + abs(n.y) + abs(n.z);
  if (n.y < 0.0) n.xz = (1.0 - abs(n.zx)) * vec2(n.x < 0.0 ? -1.0 : 1.0, n.z < 0.0 ? -1.0 : 1.0);
  outColor = vec4(min(t.rgb, 1.0), 1.0);
  outShape = vec4(n.xz * 0.5 + 0.5, vSide.w, vDeep);
}`, ["uRight", "uTop", "uToward", "uBall", "uKeep"]);

const stoneShotProgram = compile(`${HEAD}
layout(location = 0) in vec2 aCorner;
${TREE_PLACE}
uniform vec2 uBall;
out vec2 vCorner;
out vec3 vRel;
flat out float vReach;
flat out float vApart;
flat out vec3 vColor;
flat out vec4 vTurns; // cosine & sine of the turn of the two closest pictures
flat out vec4 vFrames; // column of both, row, share of the second
flat out vec2 vTilt; // sine & cosine
flat out vec3 vSun; // in the axes of the stone
flat out float vFade;
void main() {
  place();
  vec3 mid = foot + up * (uBall.x * size);
  vec3 toward = -normalize(mid);
  vec3 own = vec3(dot(toward, east), dot(toward, up), dot(toward, north));
  vec3 right = normalize(east * own.z - north * own.x), top = normalize(up - toward * own.y);
  // Nothing to draw where the whole model stands
  vFade = smoothstep(0.8 * nearEnd, 0.9 * nearEnd, dist);
  float r = vFade <= 0.0 ? 0.0 : uBall.y * size;
  vec3 pos = mid + (right * aCorner.x * broad + top * aCorner.y) * r;
  float turn = atan(own.z, own.x) / 6.2831853 * ${STONE_TURNS}.0, first = floor(turn);
  float tilt = degrees(asin(clamp(own.y, -1.0, 1.0))) + 12.0 * (chance(9.0) - 0.5);
  float row = tilt < 22.0 ? 0.0 : tilt < 56.0 ? 1.0 : 2.0;
  vFrames = vec4(mod(first, ${STONE_TURNS}.0), mod(first + 1.0, ${STONE_TURNS}.0), row, smoothstep(0.25, 0.75, turn - first));
  vec2 a = vec2(first, first + 1.0) * 6.2831853 / ${STONE_TURNS}.0;
  vTurns = vec4(cos(a.x), sin(a.x), cos(a.y), sin(a.y));
  float e = radians(row < 0.5 ? ${SHOT_TILTS[0]}.0 : row < 1.5 ? ${SHOT_TILTS[1]}.0 : ${SHOT_TILTS[2]}.0);
  vTilt = vec2(sin(e), cos(e));
  vec3 l = normalize(uLightDir);
  vSun = vec3(dot(l, east), dot(l, up), dot(l, north));
  vCorner = aCorner;
  vRel = pos;
  vReach = uBall.y * size;
  vApart = smoothstep(500.0, 1800.0, dist / uMetre);
  vColor = stoneTone() * 2.0;
  gl_Position = uViewProjRot * vec4(pos, 1.0);
}`, `${HEAD}
in vec2 vCorner;
in vec3 vRel;
flat in float vReach;
flat in float vApart;
flat in vec3 vColor;
flat in vec4 vTurns, vFrames;
flat in vec2 vTilt;
flat in vec3 vSun;
flat in float vFade;
flat in vec2 vShade;
uniform vec3 uLightDir;
uniform sampler2DArray uShots;
uniform sampler2DArray uShotShape;
uniform float uLayer;
uniform vec2 uBall;
${SHADOW_GLSL}${AMBIENT_GLSL}
${TREE_LIGHT}
${LEAF_EDGE}
out vec4 outColor;
void main() {
  float fade = clamp(vFade * 1.25 - 0.25 * grain(gl_FragCoord.xy), 0.0, 1.0);
  if (fade < 0.05) discard;
  vec2 grid = vec2(${STONE_TURNS}.0, ${SHOT_TILTS.length}.0), inside = clamp(vCorner * 0.5 + 0.5, 0.01, 0.99);
  vec2 dx = dFdx(vCorner) * 0.5 / grid, dy = dFdy(vCorner) * 0.5 / grid;
  vec3 one = vec3((vec2(vFrames.x, vFrames.z) + inside) / grid, uLayer), two = vec3((vec2(vFrames.y, vFrames.z) + inside) / grid, uLayer);
  float share = vFrames.w;
  vec4 t = share < 1.0 ? textureGrad(uShots, one, dx, dy) : vec4(0.0);
  if (share > 0.0) t = mix(t, textureGrad(uShots, two, dx, dy), share);
  vec2 res = grid * ${STONE_PX}.0;
  float alpha = fade * leafEdge(t.a, dx * res, dy * res);
  if (alpha < 0.05) discard;
  vec4 s = share < 1.0 ? textureGrad(uShotShape, one, dx, dy) : vec4(0.0);
  if (share > 0.0) s = mix(s, textureGrad(uShotShape, two, dx, dy), share);
  // Side & place of what is seen, in the axes of the stone
  vec3 n = vec3(s.x * 2.0 - 1.0, 0.0, s.y * 2.0 - 1.0);
  n.y = 1.0 - abs(n.x) - abs(n.z);
  if (n.y < 0.0) n.xz = (1.0 - abs(n.zx)) * vec2(n.x < 0.0 ? -1.0 : 1.0, n.z < 0.0 ? -1.0 : 1.0);
  n = normalize(n);
  // It bulges out of its picture. From afar the maps are too coarse for a stone, which would hide the sun from itself.
  vec3 toSun = normalize(uLightDir);
  float hidden = vApart >= 1.0 ? 1.0 : mix(sunReaches(vRel + (toSun * 0.4 - normalize(vRel) * (s.w * 2.0 - 1.0)) * vReach, toSun, 0.9 * vReach), 1.0, vApart);
  float open = vShade.y * s.z;
  open *= ambientOpen(vRel, open);
  outColor = vec4(litMatter(t.rgb * vColor, n, vec3(0.0, 1.0, 0.0), vSun, min(vShade.x, hidden), open), alpha);
}`, PLACE_UNIFORMS);

const stoneCaster = compile(STONE_VS, `${HEAD}
void main() {}`, PLACE_UNIFORMS);
// The picture of a stone as the sun sees it, a little behind its middle
const stoneShotCaster = compile(`${HEAD}
layout(location = 0) in vec2 aCorner;
${TREE_PLACE}
uniform vec2 uBall;
out vec2 vCorner;
flat out vec2 vFrame;
void main() {
  place();
  vec3 l = normalize(uLightDir), own = vec3(dot(l, east), dot(l, up), dot(l, north));
  vec3 right = normalize(east * own.z - north * own.x), top = normalize(up - l * own.y);
  vec3 pos = foot + (up * uBall.x + (right * aCorner.x * broad + top * aCorner.y - l * 0.35) * uBall.y) * size;
  float tilt = degrees(asin(clamp(own.y, -1.0, 1.0)));
  vFrame = vec2(mod(floor(atan(own.z, own.x) / 6.2831853 * ${STONE_TURNS}.0 + 0.5), ${STONE_TURNS}.0), tilt < 22.0 ? 0.0 : tilt < 56.0 ? 1.0 : 2.0);
  vCorner = aCorner;
  gl_Position = uViewProjRot * vec4(pos, 1.0);
}`, `${HEAD}
in vec2 vCorner;
flat in vec2 vFrame;
uniform sampler2DArray uShots;
uniform float uLayer;
void main() {
  vec2 grid = vec2(${STONE_TURNS}.0, ${SHOT_TILTS.length}.0), inside = clamp(vCorner * 0.5 + 0.5, 0.01, 0.99);
  if (textureGrad(uShots, vec3((vFrame + inside) / grid, uLayer), dFdx(vCorner) * 0.5 / grid, dFdy(vCorner) * 0.5 / grid).a < 0.4) discard;
}`, PLACE_UNIFORMS);

const shotVao = (() => {
  const vao = gl.createVertexArray();
  gl.bindVertexArray(vao);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  for (let k = 4; k <= 7; k++) {
    gl.enableVertexAttribArray(k);
    gl.vertexAttribDivisor(k, 1);
  }
  gl.bindVertexArray(null);
  return vao;
})();

// Those that read the shadows & the occlusion of the picture
const plantPrograms = [twigProgram, leavesProgram, woodProgram, shotProgram, stoneProgram, grassProgram, stoneShotProgram].map((p) => p.program);
// ---------------- Models of stones & grass: 1 unit high, before the stretch ----------------
const VERTEX = 36; // bytes: place (3 f32), normal & light seen (4 i8), picture (2 f32), layer, rank, tone (4 u8), way to the middle (4 i16)

class Plant {
  constructor(seed) {
    this.parts = [];
    this.rnd = randomFrom(seed + 3);
  }
  // Something drawn as long as the plant is close enough for its rank, from 0 (always) to 1 (at one's feet only)
  part(rank) {
    const part = { rank, v: [], i: [] };
    this.parts.push(part);
    return part;
  }
  vertex(part, p, n, u, v, layer, { off = [0, 0, 0], tone = 0.5, open = 1 } = {}) {
    part.v.push([p, n, u, v, layer, off, tone, open]);
    return part.v.length - 1;
  }
  // A picture of leaves: its stalk at `root`, growing along `up`, `right` across; bent by `sag`.
  card(root, up, right, w, h, leaf, { rank = 0, normalAt, openAt = () => 1, tone = 0.5, bends = 1, sag = 0 }) {
    const part = this.part(rank), rows = [root];
    let p = root, dir = up;
    for (let i = 1; i <= bends; i++) {
      p = v3Add(p, v3Scale(dir, h / bends));
      rows.push(p);
      dir = v3Norm(v3Add(dir, [0, -sag / bends, 0]));
    }
    const middle = v3Scale(v3Add(rows[0], p), 0.5);
    rows.forEach((row, i) => {
      for (const s of [-1, 1]) {
        const at = v3Add(row, v3Scale(right, (s * w) / 2));
        this.vertex(part, at, normalAt(at), (s + 1) / 2, i / bends, layerOf[leaf], { off: v3Sub(at, middle), tone, open: openAt(at) });
      }
      if (i) { const q = part.v.length; part.i.push(q - 4, q - 3, q - 2, q - 3, q - 1, q - 2); }
    });
  }
  direction() {
    const y = this.rnd() * 2 - 1, a = this.rnd() * 6.2832, r = Math.sqrt(1 - y * y);
    return [Math.cos(a) * r, y, Math.sin(a) * r];
  }
}

// ---------------- Stones ----------------
const isoSphere = (() => {
  const made = [];
  return (level) => {
    if (made[level]) return made[level];
    if (!level) {
      const g = (1 + Math.sqrt(5)) / 2, at = [];
      for (const [a, b] of [[1, g], [-1, g], [1, -g], [-1, -g]]) at.push([0, a, b], [a, b, 0], [b, 0, a]);
      const points = at.map(v3Norm), faces = [];
      for (let i = 0; i < 12; i++) for (let j = i + 1; j < 12; j++) for (let k = j + 1; k < 12; k++) {
        const [a, b, c] = [points[i], points[j], points[k]], near = (p, q) => v3Dot(p, q) > 0.4;
        if (near(a, b) && near(b, c) && near(a, c)) faces.push(v3Dot(v3Cross(v3Sub(b, a), v3Sub(c, a)), a) > 0 ? [i, j, k] : [i, k, j]);
      }
      return (made[0] = { points, faces });
    }
    const { points: old, faces: large } = isoSphere(level - 1), points = [...old], faces = [], halves = new Map();
    const half = (i, j) => {
      const key = Math.min(i, j) * 65536 + Math.max(i, j);
      if (!halves.has(key)) halves.set(key, points.push(v3Norm(v3Add(old[i], old[j]))) - 1);
      return halves.get(key);
    };
    for (const [a, b, c] of large) { const [d, e, f] = [half(a, b), half(b, c), half(c, a)]; faces.push([a, d, f], [d, b, e], [f, e, c], [d, e, f]); }
    return (made[level] = { points, faces });
  };
})();

function lumps(seed) {
  const hash = (x, y, z) => { let h = (Math.imul(x, 374761393) ^ Math.imul(y, 668265263) ^ Math.imul(z, 2147483647) ^ Math.imul(seed, 1274126177)) >>> 0; h = Math.imul(h ^ (h >>> 13), 1274126177) >>> 0; return ((h ^ (h >>> 16)) >>> 0) / 4294967296; };
  return (p, f) => {
    const q = p.map((v) => v * f + 40), i = q.map(Math.floor), t = q.map((v, k) => v - i[k]).map((v) => v * v * (3 - 2 * v));
    let sum = 0;
    for (let k = 0; k < 8; k++) sum += hash(i[0] + (k & 1), i[1] + ((k >> 1) & 1), i[2] + (k >> 2)) * (k & 1 ? t[0] : 1 - t[0]) * ((k >> 1) & 1 ? t[1] : 1 - t[1]) * (k >> 2 ? t[2] : 1 - t[2]);
    return sum - 0.5;
  };
}

// What is left between planes. Three pairs of joints give the block, "cuts" break its corners off; the lower "crisp", the
// more its edges are worn. A third of it is buried.
function stone(p, level, seed, { cuts, crisp, flat, rough }) {
  const { rnd } = p, noise = lumps(seed);
  const x = p.direction(), y = v3Norm(v3Cross(x, p.direction())), z = v3Cross(x, y);
  const planes = [x, y, z].flatMap((a, i) => [1, -1].map((s) => ({ n: v3Norm(v3Add(v3Scale(a, s), v3Scale(p.direction(), 0.22))), d: 0.36 + 0.07 * i + 0.08 * rnd() })));
  for (let i = 0; i < cuts; i++) planes.push({ n: p.direction(), d: 0.44 + 0.12 * rnd() });
  const at = (u) => {
    let sum = 0;
    for (const { n, d } of planes) sum += (Math.max(0, v3Dot(n, u)) / d) ** crisp;
    const r = sum ** (-1 / crisp) * (1 + rough * (1.3 * noise(u, 2.1) + 0.7 * noise(u, 5.3) + 0.35 * noise(u, 11)));
    return [u[0] * r, (u[1] * r * flat + 0.14) / TALL, u[2] * r];
  };
  const { points, faces } = isoSphere(level), part = p.part(0);
  for (const u of points) {
    const s = v3Norm(v3Cross(u, Math.abs(u[1]) > 0.8 ? [1, 0, 0] : [0, 1, 0])), t = v3Cross(u, s), e = 0.03, q = at(u);
    const slope = (d) => v3Sub(at(v3Norm(v3Add(u, v3Scale(d, e)))), at(v3Norm(v3Sub(u, v3Scale(d, e)))));
    const n = v3Cross(slope(s), slope(t)), out = v3Norm(v3Scale(n, v3Dot(n, u) < 0 ? -1 : 1));
    // The ground hides the sky from the lower sides.
    p.vertex(part, q, out, 0, 0, NO_PICTURE, { open: mix(0.30, 1, clamp01(q[1] / 0.28)) * mix(0.72, 1, clamp01(0.7 + 0.5 * out[1])) });
  }
  part.i.push(...faces.flat());
  return p;
}

// Prisms of basalt, broken at different heights
function columns(p) {
  const { rnd } = p;
  for (const [x, z, h] of [[0, 0, 1], [0.34, 0.02, 0.8], [0.16, 0.3, 0.88], [-0.18, 0.29, 0.62], [-0.34, -0.03, 0.72], [0.17, -0.3, 0.55], [-0.17, -0.3, 0.93]]) {
    const part = p.part(0), tilt = [(rnd() - 0.5) * 0.25, (rnd() - 0.5) * 0.25], corners = Array.from({ length: 6 }, (_, i) => { const a = (i + 0.25 * (rnd() - 0.5)) * 1.0472, r = 0.17 + 0.03 * rnd(); return [r * Math.cos(a), r * Math.sin(a)]; });
    const ring = (y, wide, slant) => corners.map(([a, b]) => [x + a * wide, y + slant * (a * tilt[0] + b * tilt[1]), z + b * wide]);
    const open = (y) => mix(0.25, 1, clamp01(y / 0.7));
    const courses = [ring(-0.4, 1, 0), ring(h * 0.45, 0.98, 0), ring(h - 0.03, 0.97, 1), ring(h, 0.86, 1)];
    for (let c = 0; c < 3; c++) for (let i = 0; i < 6; i++) {
      const j = (i + 1) % 6, quad = [courses[c][i], courses[c][j], courses[c + 1][i], courses[c + 1][j]];
      const n = v3Norm(v3Cross(v3Sub(quad[2], quad[0]), v3Sub(quad[1], quad[0]))), at = part.v.length;
      for (const q of quad) p.vertex(part, q, n, 0, 0, NO_PICTURE, { open: open(q[1]) * 0.9 });
      part.i.push(at, at + 2, at + 1, at + 1, at + 2, at + 3);
    }
    const top = part.v.length, n = v3Norm([-tilt[0], 1, -tilt[1]]);
    p.vertex(part, [x, h, z], n, 0, 0, NO_PICTURE);
    for (const q of courses[3]) p.vertex(part, q, n, 0, 0, NO_PICTURE);
    for (let i = 0; i < 6; i++) part.i.push(top, top + 1 + ((i + 1) % 6), top + 1 + i);
  }
  return p;
}

// The last of `Kind` in flora.rs. Stones come at several levels of detail.
const MODELS = [
  (p, level) => stone(p, level, 5, { cuts: 7, crisp: 26, flat: 0.85, rough: 0.10 }), // Block
  (p, level) => stone(p, level, 8, { cuts: 9, crisp: 7, flat: 0.80, rough: 0.13 }), // Boulder
  (p) => columns(p),
  (p) => { // A patch of grass 1 unit in radius, see the scale in its shader
    for (let i = 0; i < 64; i++) {
      const a = i * 2.39996, r = Math.sqrt((i + 0.5) / 64), b = p.rnd() * 6.2832, lean = 0.15 + 0.45 * p.rnd(), out = p.rnd() * 6.2832;
      const up = v3Norm([Math.cos(out) * lean, 1, Math.sin(out) * lean]), h = 0.65 + 0.4 * p.rnd();
      p.card([Math.cos(a) * r, -0.10, Math.sin(a) * r], up, [Math.cos(b), 0, Math.sin(b)], 0.52, h, "grass", { rank: p.rnd(), normalAt: () => [0, 1, 0], tone: p.rnd(), openAt: (q) => mix(0.25, 1, clamp01((q[1] + 0.1) * 1.2)) });
    }
    return p;
  },
  (p) => { // Flowers among grass
    for (let i = 0; i < 9; i++) {
      const a = i * 2.39996, r = 0.55 * Math.sqrt((i + 0.5) / 9), b = p.rnd() * 6.2832;
      p.card([Math.cos(a) * r, -0.05, Math.sin(a) * r], v3Norm([0.3 * Math.cos(b), 1, 0.3 * Math.sin(b)]), [Math.cos(b), 0, Math.sin(b)], 0.42, 0.95, i % 3 ? "grass" : "bloom", { rank: 0.5 * p.rnd(), normalAt: () => [0, 1, 0], tone: p.rnd(), openAt: (q) => mix(0.3, 1, clamp01(q[1] * 1.4)) });
    }
    return p;
  },
];

const models = MODELS.map((build, k) => {
  const i = FIRST_STONE + k;
  const pack = (plant) => {
    const parts = plant.parts.sort((a, b) => a.rank - b.rank);
    const count = parts.reduce((n, p) => n + p.v.length, 0), bytes = new ArrayBuffer(count * VERTEX), view = new DataView(bytes);
    const index = new Uint16Array(parts.reduce((n, p) => n + p.i.length, 0));
    let n = 0, at = 0, reach = 0, top = 0;
    const ends = [];
    const s8 = (x) => Math.round(Math.max(-1, Math.min(1, x)) * 127), u8 = (x) => Math.round(clamp01(x) * 255);
    for (const part of parts) {
      for (const k of part.i) index[at++] = n + k;
      for (const [p, normal, u, v, layer, off, tone, open] of part.v) {
        const o = n++ * VERTEX;
        reach = Math.max(reach, Math.hypot(p[0], p[2]));
        top = Math.max(top, p[1] * TALL);
        [p[0], p[1] * TALL, p[2]].forEach((x, k) => view.setFloat32(o + k * 4, x, true));
        const flat = v3Norm([normal[0], normal[1] / TALL, normal[2]]);
        flat.forEach((x, k) => view.setInt8(o + 12 + k, s8(x)));
        view.setInt8(o + 15, s8(open));
        view.setFloat32(o + 16, u, true);
        view.setFloat32(o + 20, v, true);
        [layer, u8(part.rank), u8(tone), 0].forEach((x, k) => view.setUint8(o + 24 + k, x));
        [off[0], off[1] * TALL, off[2]].forEach((x, k) => view.setInt16(o + 28 + k * 2, Math.round((x / OFFSET_MAX) * 32767), true));
      }
      ends.push({ rank: part.rank, end: at });
    }
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, bytes, gl.STATIC_DRAW);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, index, gl.STATIC_DRAW);
    [[0, 3, gl.FLOAT, false, 0], [1, 4, gl.BYTE, true, 12], [2, 2, gl.FLOAT, false, 16], [3, 4, gl.UNSIGNED_BYTE, false, 24], [8, 3, gl.SHORT, true, 28]].forEach(([loc, size, type, norm, from]) => {
      gl.enableVertexAttribArray(loc);
      gl.vertexAttribPointer(loc, size, type, norm, VERTEX, from);
    });
    for (let k = 4; k <= 7; k++) {
      gl.enableVertexAttribArray(k);
      gl.vertexAttribDivisor(k, 1);
    }
    gl.bindVertexArray(null);
    // How much of the list to draw when only the parts up to a rank are left
    const upTo = (rank) => ends.reduce((n, e) => (e.rank <= rank ? e.end : n), 0);
    return { vao, count: index.length, upTo, reach, top };
  };
  const levels = i === FIRST_STONE || i === FIRST_STONE + 1 ? [3, 2, 1] : [0];
  const plants = levels.map((level) => { const plant = new Plant(i); build(plant, level); return plant; }), made = plants.map(pack);
  const { top, reach } = made[0], middle = top / 2;
  // Sphere around the model, for its pictures
  return { levels: made, middle, radius: Math.hypot(middle, reach) * 1.02 };
});

// ---------------- Painting ----------------
compiled();
const strokeTools = (() => {
  const vao = gl.createVertexArray(), buf = gl.createBuffer();
  gl.bindVertexArray(vao);
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  for (let k = 0; k < 4; k++) {
    gl.enableVertexAttribArray(k);
    gl.vertexAttribPointer(k, 4, gl.FLOAT, false, STROKE * 4, k * 16);
    gl.vertexAttribDivisor(k, 1);
  }
  return { vao, buf };
})();
function drawStrokes(spray, px) {
  spray.strokes.sort((a, b) => a[0] - b[0]);
  gl.useProgram(leafPainter.program);
  gl.uniform1f(leafPainter.loc.uPx, px);
  gl.bindVertexArray(strokeTools.vao);
  gl.bindBuffer(gl.ARRAY_BUFFER, strokeTools.buf);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(spray.strokes.flatMap((s) => s.slice(1))), gl.STREAM_DRAW);
  gl.disable(gl.DEPTH_TEST);
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, spray.strokes.length);
}
const meadowAlbum = album({ w: LEAF_PX, h: LEAF_PX, count: LAYERS.length, levels: Math.log2(LEAF_PX) + 1, wrap: gl.REPEAT });
LAYERS.forEach((name, k) => meadowAlbum.paint(k, () => {
  const spray = new Spray(MEADOW_COLORS[name], randomFrom({ grass: 20, bloom: 21 }[name] + 11));
  SPRAYS[name](spray);
  drawStrokes(spray, LEAF_PX);
}));
meadowAlbum.close();
const barkAlbum = album({ w: LEAF_PX, h: LEAF_PX, count: BARK_NAMES.length, levels: Math.log2(LEAF_PX) + 1, wrap: gl.REPEAT, smoothly: true });
BARK_NAMES.forEach((_, k) => barkAlbum.paint(k, () => {
  const { program, loc } = barkPainters[k];
  gl.useProgram(program);
  gl.uniform1i(loc.uOctaves, 4);
  gl.disable(gl.DEPTH_TEST);
  gl.bindVertexArray(blankVao);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
}));
barkAlbum.close();
for (const p of barkPainters) gl.deleteProgram(p.program);

const viewsAround = (turns, draw) => SHOT_TILTS.forEach((tilt, j) => {
  for (let i = 0; i < turns; i++) {
    const a = (i / turns) * 2 * Math.PI, e = (tilt * Math.PI) / 180;
    const toward = [Math.cos(a) * Math.cos(e), Math.sin(e), Math.sin(a) * Math.cos(e)], right = [Math.sin(a), 0, -Math.cos(a)];
    draw(i, j, toward, right, v3Cross(toward, right));
  }
});
// Their side (on an octahedron opened from the top), the share of the sky & the depth
const stoneAlbum = album({ w: STONE_PX * STONE_TURNS, h: STONE_PX * SHOT_TILTS.length, count: PICTURED - FIRST_STONE, over: 2, levels: 6 });
for (let k = 0; k < PICTURED - FIRST_STONE; k++) stoneAlbum.paint(k, () => {
  const { program: p, loc: at } = stonePainter, m = models[k], level = m.levels[Math.min(1, m.levels.length - 1)];
  gl.useProgram(p);
  gl.uniform2f(at.uKeep, 1, 0.45);
  gl.uniform2f(at.uBall, m.middle, m.radius);
  gl.enable(gl.DEPTH_TEST);
  gl.bindVertexArray(level.vao);
  // Attributes of items are not read, but must point somewhere.
  for (let i = 4; i <= 7; i++) gl.disableVertexAttribArray(i);
  viewsAround(STONE_TURNS, (i, j, toward, right, top) => {
    gl.uniform3fv(at.uToward, toward);
    gl.uniform3fv(at.uRight, right);
    gl.uniform3fv(at.uTop, top);
    gl.viewport(i * STONE_PX * 2, j * STONE_PX * 2, STONE_PX * 2, STONE_PX * 2);
    gl.drawElements(gl.TRIANGLES, level.count, gl.UNSIGNED_SHORT, 0);
  });
  for (let i = 4; i <= 7; i++) gl.enableVertexAttribArray(i);
});
stoneAlbum.close();
gl.deleteProgram(stonePainter.program);

// ---------------- Meshes without vertices: only the order in which the shaders number their corners ----------------
const orders = (() => {
  const make = (list) => {
    const buf = gl.createBuffer(), wide = list.reduce((a, b) => Math.max(a, b), 0) > 65535;
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, buf);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, wide ? new Uint32Array(list) : new Uint16Array(list), gl.STATIC_DRAW);
    return { buf, type: wide ? gl.UNSIGNED_INT : gl.UNSIGNED_SHORT };
  };
  gl.bindVertexArray(null);
  const sheets = (many, side) => { // of side x 2 corners
    const list = [];
    for (let i = 0; i < many; i++) for (let x = 0; x < side - 1; x++) { const o = i * side * 2 + x; list.push(o, o + 1, o + side, o + 1, o + side + 1, o + side); }
    return { ...make(list), each: 6 * (side - 1), corners: side * 2 };
  };
  const tubes = (many, sides, rings) => {
    const list = [], row = sides + 1;
    for (let i = 0; i < many; i++) for (let y = 0; y < rings; y++) for (let x = 0; x < sides; x++) { const o = i * row * (rings + 1) + y * row + x; list.push(o, o + 1, o + row, o + 1, o + row + 1, o + row); }
    return { ...make(list), each: 6 * sides * rings, sides, rings };
  };
  return { flat: sheets(5600, 2), bent: sheets(5600, 3), bark: tubes(FINE_PIECES, QUALITY === 2 ? 30 : 16, QUALITY === 2 ? 5 : 3), stout: tubes(40, 24, 1), round: tubes(6000, 8, 1), rough: tubes(6000, 5, 1), thin: tubes(6000, 3, 1) };
})();

const whole = TreeGen.SPECIES.map((sp) => Boolean(FOLIAGE[sp.leaf].long)); // plants whose twigs all stay

// ---------------- Individuals at hand: grown in workers when they come into view, forgotten when room is short ----------------
const grove = (() => {
  const { SPECIES, PICKS } = TreeGen, kinds = SPECIES.length;
  const table = (format, w, h, inner, type, data) => {
    const tex = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texStorage2D(gl.TEXTURE_2D, 1, format, w, h);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    if (data) gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, w, h, inner, type, data);
    return tex;
  };
  const knots = table(gl.RGBA32UI, KNOTS_W, KNOTS_H, gl.RGBA_INTEGER, gl.UNSIGNED_INT);
  const words = new Uint32Array(PICKS_MOST * 2 * 4 * kinds).fill(NOBODY), who = table(gl.RGBA32UI, PICKS_MOST * 2, kinds, gl.RGBA_INTEGER, gl.UNSIGNED_INT, words);
  const all = PICKS.map((list, kind) => list.map((p, pick) => ({ kind, pick, crowd: p.crowd, state: "none", first: -1, rows: 0, layer: -1, seen: -1e9, near: Infinity, made: null })));
  let frameNow = 0, changed = true;

  // Leaves of each species, painted when they are first needed
  const blades = album({ w: LEAF_PX / 2, h: LEAF_PX / 2, count: LEAVES.length, levels: Math.log2(LEAF_PX), half: 1 }), leaves = album({ w: LEAF_PX, h: LEAF_PX, count: LEAVES.length, over: 2, levels: Math.log2(LEAF_PX) + 1, half: 1, smoothly: QUALITY === 2 }), boughs = album({ w: LEAF_PX / 2, h: LEAF_PX / 2, count: LEAVES.length, over: 2, levels: Math.log2(LEAF_PX), half: 1 });
  const parts = new Float32Array(MOST_PARTS * 3 * 4 * LEAVES.length * 4), twigs = table(gl.RGBA32F, MOST_PARTS * 3, LEAVES.length * 4, gl.RGBA, gl.FLOAT, parts), partsOf = LEAVES.map(() => 0);
  function paintLeaves(layer) {
    const f = FOLIAGE[LEAVES[layer]], rnd = randomFrom(layer * 7 + 11);
    blades.paint(layer, () => {
      const spray = new Spray(f.color, rnd);
      for (let k = 0; k < 4; k++) { spray.tile = [k & 1, k >> 1]; spray.stretch = 1; f.blade(spray, k); }
      drawStrokes(spray, LEAF_PX / 2);
    });
    const rows = new Float32Array(MOST_PARTS * 3 * 4 * 4);
    for (let k = 0; k < 4; k++) {
      const t = new Twig(rnd);
      t.narrow = f.blade.narrow ? 8 : 0;
      f.twig(t, k);
      if (!f.long) t.fit();
      // Two leaves never lie at the same depth.
      t.parts.forEach((p, i) => rows.set([...p.at.map((v, c) => (c === 2 ? v + 0.0007 * i : v)), p.len, ...p.up, p.half, ...p.face, p.code + Math.min(0.98, p.tone)], (k * MOST_PARTS * 3 + i * 3) * 4));
      partsOf[layer] = Math.max(partsOf[layer], t.parts.length);
    }
    gl.bindTexture(gl.TEXTURE_2D, twigs);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, layer * 4, MOST_PARTS * 3, 4, gl.RGBA, gl.FLOAT, rows);
    leaves.paint(layer, () => {
      const { program: p, loc: at } = partPainter;
      gl.useProgram(p);
      bindTo(0, gl.TEXTURE_2D_ARRAY, blades.color);
      bindTo(1, gl.TEXTURE_2D_ARRAY, blades.shape);
      bindTo(2, gl.TEXTURE_2D, twigs);
      gl.uniform1i(at.uLeaves, 0);
      gl.uniform1i(at.uLeafShape, 1);
      gl.uniform1i(at.uTwigs, 2);
      gl.uniform1f(at.uLayer, layer);
      gl.enable(gl.DEPTH_TEST);
      gl.bindVertexArray(blankVao);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, orders.bent.buf);
      for (let k = 0; k < 4; k++) {
        gl.uniform2i(at.uRow, layer * 4 + k, k);
        gl.drawElements(gl.TRIANGLES, partsOf[layer] * orders.bent.each, orders.bent.type, 0);
      }
    });
    boughs.paint(layer, () => {
      const { program: p, loc: at } = boughPainter;
      gl.useProgram(p);
      bindTo(0, gl.TEXTURE_2D_ARRAY, leaves.color);
      bindTo(1, gl.TEXTURE_2D_ARRAY, leaves.shape);
      gl.uniform1i(at.uLeaves, 0);
      gl.uniform1i(at.uLeafShape, 1);
      gl.uniform1f(at.uLayer, layer);
      gl.enable(gl.DEPTH_TEST);
      gl.bindVertexArray(blankVao);
      for (let k = 0; k < 4; k++) (f.long ? [[0.5, 0, 0, 1]] : f.hangs ? Array.from({ length: 8 }, (_, i) => [0.18 + 0.64 * rnd(), 0.52 * (i >> 1) / 3, 0.2 * (rnd() - 0.5), 0.46]) : Array.from({ length: 13 }, (_, i) => {
        // On side branches of its own: sky shows between them
        const t = i / 12, side = i % 2 ? 1 : -1, out = i === 12 ? 0 : i % 4 < 2 ? 0.02 : (0.08 + 0.18 * rnd()) * (1 - 0.5 * t);
        return [0.5 + side * out, i === 12 ? 0.62 : 0.02 + 0.56 * t + 0.35 * out, i === 12 ? 0 : side * (0.35 + 0.75 * rnd()), 0.36 - 0.07 * rnd()];
      })).forEach((part, i) => {
        gl.uniform4f(at.uPart, ...part);
        gl.uniform3f(at.uWhere, f.long ? k : Math.floor(4 * rnd()), k, 0.9 * rnd());
        gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      });
    });
  }
  const painted = LEAVES.map(() => false);

  // Rows of the texture of numbers
  const used = new Uint8Array(KNOTS_H);
  const roomFor = (rows) => {
    for (let y = 0, run = 0; y < KNOTS_H; y++) { run = used[y] ? 0 : run + 1; if (run === rows) return y - rows + 1; }
    return -1;
  };
  const forget = (t) => {
    used.fill(0, t.first, t.first + t.rows);
    if (t.layer >= 0) layers[t.layer] = null;
    Object.assign(t, { state: "none", first: -1, rows: 0, layer: -1, made: null, as: null });
    changed = true;
  };
  const oldest = (wanted) => all.flat().filter(wanted).sort((a, b) => a.seen - b.seen)[0];

  // Pictures of plants
  const shots = album({ w: SHOT_PX * SHOT_TURNS, h: SHOT_PX * SHOT_TILTS.length, count: SHOT_LAYERS, over: 2, levels: 6, half: 1 }), layers = Array(SHOT_LAYERS).fill(null);
  const SHOT_AWAY = 0.8 * NEAR_SIZES, SHOT_FULL = 6.5; // with half of their twigs or more
  const shotsOf = (kind) => all[kind].reduce((n, o) => n + (o.layer >= 0), 0);
  // Whose picture makes room for that of `t`: one out of view, or the farthest of the species that has the most. All species
  // in view share them out: none is left without any, a ball of leaves.
  function giver(t) {
    const old = oldest((o) => o.layer >= 0 && frameNow - o.seen > 30);
    if (old) return old;
    const rich = all.reduce((best, _, kind) => (shotsOf(kind) > shotsOf(best) ? kind : best), 0);
    return shotsOf(rich) > shotsOf(t.kind) + 1 ? all[rich].filter((o) => o.layer >= 0).sort((a, b) => b.near - a.near)[0] : null;
  }
  function shoot(t) {
    let layer = layers.indexOf(null);
    if (layer < 0) {
      const old = giver(t);
      if (!old) return false;
      layer = old.layer;
      old.layer = -1;
    }
    layers[layer] = t;
    t.layer = layer;
    const { made } = t, few = Math.min(made.cards, whole[t.kind] ? made.cards : Math.ceil(1.06 * twigsAt(SHOT_AWAY, SHOT_FULL * (made.cards < FEW_CARDS ? FARTHER : 1))) + 1), px = 1172 * GROWN, least = (0.3 * SHOT_AWAY) / px;
    shots.paint(layer, () => {
      gl.enable(gl.DEPTH_TEST);
      gl.bindVertexArray(blankVao);
      bindTo(0, gl.TEXTURE_2D_ARRAY, leaves.color);
      bindTo(1, gl.TEXTURE_2D_ARRAY, barkAlbum.color);
      bindTo(2, gl.TEXTURE_2D, knots);
      bindTo(3, gl.TEXTURE_2D, who);
      bindTo(4, gl.TEXTURE_2D_ARRAY, boughs.color);
      for (const [{ program: p, loc: at }, order, count] of [[woodPainter, orders.rough, piecesAbove(made, least)], [twigPainter, orders.flat, few]]) {
        if (!count) continue;
        gl.useProgram(p);
        gl.uniform1i(at.uLeaves, 0);
        gl.uniform1i(at.uBoughs, 4);
        gl.uniform1i(at.uBarks, 1);
        gl.uniform1i(at.uKnots, 2);
        gl.uniform1i(at.uWho, 3);
        gl.uniform2ui(at.uShot, t.kind, t.pick);
        gl.uniform1f(at.uShotAway, SHOT_AWAY);
        gl.uniform1f(at.uCast, 1);
        gl.uniform1f(at.uFull, SHOT_FULL);
        gl.uniform1f(at.uPixels, px);
        gl.uniform1f(at.uThin, 0.3);
        gl.uniform2f(at.uBall, 0.5, made.ball);
        gl.uniform1i(at.uCorners, 4);
        gl.uniform3i(at.uTube, order.sides || 0, order.rings || 0, 0);
        gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, order.buf);
        viewsAround(SHOT_TURNS, (i, j, toward, right, top) => {
          gl.uniform3fv(at.uToward, toward);
          gl.uniform3fv(at.uRight, right);
          gl.uniform3fv(at.uTop, top);
          gl.viewport(i * SHOT_PX * 2, j * SHOT_PX * 2, SHOT_PX * 2, SHOT_PX * 2);
          gl.drawElements(gl.TRIANGLES, count * order.each, order.type, 0);
        });
      }
    });
    changed = true;
    return true;
  }

  // What the shaders know of each species & individual. One that is not there yet is played by its closest kin.
  const bits = new Uint32Array(1), float = new Float32Array(bits.buffer), asBits = (v) => { float[0] = v; return bits[0]; };
  function tell() {
    changed = false;
    self.version++;
    all.forEach((list, kind) => {
      const sp = SPECIES[kind], look = LOOKS[kind], f = FOLIAGE[sp.leaf], leaf = leafOf[sp.leaf], ready = list.filter((t) => t.state === "ready"), shown = ready.filter((t) => t.layer >= 0);
      const mean = linear(f.color).map((v) => Math.round(255 * Math.sqrt(v))), byte = (v) => Math.round(255 * clamp01(v));
      for (const t of list) {
        const kin = (from) => from.reduce((best, o) => { const d = Math.abs(o.pick - t.pick) + (o.crowd === t.crowd ? 0 : 20); return !best || d < best.d ? { o, d } : best; }, null)?.o;
        const as = t.state === "ready" ? t : kin(ready), pictured = as && (as.layer >= 0 ? as : kin(shown)), o = (kind * PICKS_MOST + t.pick) * 8;
        words[o] = as ? as.first * KNOTS_W : NOBODY;
        words[o + 1] = ((pictured ? pictured.layer : 255) | (leaf << 8) | (barkOf[sp.bark] << 16) | (barkOf[look.thin] << 24)) >>> 0;
        words[o + 2] = (mean[0] | (mean[1] << 8) | (mean[2] << 16) | (byte(look.turns) << 24)) >>> 0;
        words[o + 3] = 0;
        words[o + 4] = byte(f.gloss) | (byte(f.thin / 2) << 8) | (byte(f.pale / 2) << 16);
        const wide = sp.wide ? sp.wide[t.crowd ? 1 : 0] : 0.3, clear = sp.how === "palm" ? 0.7 : sp.clear ? sp.clear[t.crowd ? 1 : 0] : 0.05;
        words[o + 5] = look.way | (f.long ? 128 : 0) | (byte(wide) << 8) | (byte(clear) << 16);
        words[o + 6] = asBits(pictured ? pictured.made.ball : 0.72);
        words[o + 7] = 0;
        // The same for plants drawn whole, see NEAR
        t.as = as;
        if (as) {
          const d = as.made.data;
          t.brings = Uint32Array.of(as.first * KNOTS_W, d[0] | (d[1] << 16), as.made.limbs | (d[5] << 16), (d[3] | ((look.way | (f.long ? 128 : 0)) << 24)) >>> 0, words[o + 1], words[o + 2], words[o + 4]);
        }
      }
    });
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, who);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, PICKS_MOST * 2, kinds, gl.RGBA_INTEGER, gl.UNSIGNED_INT, words);
  }

  // Workers grow plants, the closest wanted first. One that fails gives back what it was asked for & is no longer used; without
  // any, plants grow here, one from time to time.
  const arrived = [], workers = [];
  const drop = (w) => { if (w.busy) { w.busy.state = "none"; w.busy = null; } w.worker.terminate(); if (workers.includes(w)) workers.splice(workers.indexOf(w), 1); };
  try {
    for (let k = Math.max(1, Math.min(QUALITY === 2 ? 5 : 3, (navigator.hardwareConcurrency || 4) - 2)); k > 0; k--) {
      const w = { busy: null, worker: new Worker("/treegen.js") };
      w.worker.onmessage = ({ data }) => { arrived.push([w.busy, data]); w.busy = null; };
      w.worker.onerror = w.worker.onmessageerror = () => drop(w);
      workers.push(w);
    }
  } catch { /* this browser has none */ }
  function receive([t, made]) {
    const rows = Math.ceil(made.data.length / 4 / KNOTS_W);
    let first;
    while ((first = roomFor(rows)) < 0) {
      const old = oldest((o) => o.state === "ready" && frameNow - o.seen > 30);
      if (!old) { t.state = "none"; t.later = frameNow + 900; return; } // all are in view: its kin stands for it
      forget(old);
    }
    used.fill(1, first, first + rows);
    const data = new Uint32Array(rows * KNOTS_W * 4);
    data.set(made.data);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, knots);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, first, KNOTS_W, rows, gl.RGBA_INTEGER, gl.UNSIGNED_INT, data);
    Object.assign(t, { state: "ready", first, rows, made });
    changed = true;
  }

  const self = {
    version: 0, // goes up with each plant or picture that arrives
    knots, who, twigs, blades, leaves, boughs, shots, all, partsOf, SHOT_AWAY,
    want(kind, pick, near) { const t = all[kind][pick]; if (t.seen !== frameNow) { t.seen = frameNow; t.near = near; } else if (near < t.near) t.near = near; },
    // Between two pictures: a few milliseconds of what is waited for
    step() {
      const start = performance.now(), spare = () => performance.now() - start < 2.5;
      const wanted = all.flat().filter((t) => frameNow - t.seen < 3).sort((a, b) => a.near - b.near);
      frameNow++;
      for (const t of wanted) {
        const leaf = leafOf[SPECIES[t.kind].leaf];
        if (!painted[leaf]) { painted[leaf] = true; paintLeaves(leaf); return; }
      }
      // First one of each species, then the others
      const lone = (t) => !all[t.kind].some((o) => o.state !== "none"), free = (t) => t.state === "none" && !(t.later > frameNow);
      const nextOne = () => wanted.find((t) => free(t) && lone(t)) || wanted.find(free);
      if (!workers.length && !arrived.length && frameNow % 12 === 0) {
        const next = nextOne();
        if (next) { next.state = "asked"; try { const made = TreeGen.make(next.kind, next.pick); made.thin = Float32Array.from(made.thin); arrived.push([next, made]); } catch (e) { next.state = "failed"; console.error(e); } }
      }
      for (const w of [...workers]) {
        if (w.busy) continue;
        const next = nextOne();
        if (!next) break;
        next.state = "asked";
        w.busy = next;
        w.worker.postMessage([next.kind, next.pick]);
      }
      for (let k = 0; k < 3 && arrived.length && (!k || spare()); k++) receive(arrived.shift());
      if (changed) tell();
      const bare = wanted.filter((t) => t.state === "ready" && t.layer < 0 && painted[leafOf[SPECIES[t.kind].leaf]]);
      // Every other time: the card has 36 views to draw. First the species that have the fewest.
      if (bare.length && frameNow % 2) shoot(bare.reduce((best, t) => (shotsOf(t.kind) < shotsOf(best.kind) ? t : best)));
      if (changed) tell();
    },
    ready: () => all.flat().every((t) => frameNow - t.seen > 5 || t.state === "failed" || t.later > frameNow || (t.state === "ready" && (t.layer >= 0 || (!layers.includes(null) && !giver(t))))),
  };
  return self;
})();
// Whether all that is in view is final
function plantsReady() { return !awaited && grove.ready(); }
frame.add("shadow", -10, () => {
  gl.disable(gl.CULL_FACE);
  grove.step();
  gl.disable(gl.CULL_FACE);
  gl.bindVertexArray(null);
});

// ---------------- Items of the tiles ----------------
// Reads what follows the texture of a tile: `{ buf, words, runs: [{ kind, first, count }] }`, or null.
function readScatter(bytes, offset) {
  if (bytes.byteLength < offset + KIND_COUNT * 4) return null;
  const head = new DataView(bytes, offset, KIND_COUNT * 4);
  const runs = [];
  let first = 0;
  for (let kind = 0; kind < KIND_COUNT; kind++) {
    const count = head.getUint32(kind * 4, true);
    if (count) runs.push({ kind, first, count });
    first += count;
  }
  if (!first) return null;
  const words = new Uint32Array(bytes.slice(offset + KIND_COUNT * 4, offset + KIND_COUNT * 4 + first * SCATTER_BYTES));
  const buf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  // The items, then room for those of the far pictures, see `choose`
  gl.bufferData(gl.ARRAY_BUFFER, words.byteLength * 2.25, gl.DYNAMIC_DRAW);
  gl.bufferSubData(gl.ARRAY_BUFFER, 0, words);
  return { buf, words, runs, places: null, crowded: false, who: null, wants: null, far: null };
}

const SIZE_OF = Float32Array.from({ length: 256 }, (_, b) => 0.1 * 2 ** (b / 28));

// Which individual stands where. Its age follows its size, its shape that of its neighbors; two alike never stand side by side.
function choose(s, tileM) {
  const { PICKS } = TreeGen, bytes = new Uint8Array(s.words.buffer), n = s.words.length / 4, who = new Uint8Array(n * 4), wants = [], step = tileM / 65536;
  const cell = 34, wide = Math.ceil(tileM / cell) + 1, heads = new Int32Array(wide * wide).fill(-1), next = new Int32Array(n);
  for (const { kind, first, count } of s.runs) {
    if (kind >= FIRST_STONE) continue;
    const [low, tallest] = TreeGen.SPECIES[kind].stands || TreeGen.SPECIES[kind].high, high = Math.min(tallest, SIZE_OF[255]), list = PICKS[kind], woods = list.findIndex((p) => p.crowd), each = woods < 0 ? list.length : woods, near = new Float32Array(list.length), used = new Uint8Array(list.length);
    for (let i = first; i < first + count; i++) {
      const uv = s.words[i * 4], x = (uv & 0xffff) * step, y = (uv >>> 16) * step, size = SIZE_OF[bytes[i * 16 + 9]], share = bytes[i * 16 + 15] / 255;
      let hash = Math.imul(uv ^ Math.imul(bytes[i * 16 + 10] + 1, 2654435761), 1597334677) >>> 0;
      const from = woods >= 0 && share > 0.46 + 0.20 * ((hash >>> 24) / 255) ? woods : 0, age = clamp01((size - low) / (high - low)) * (each - 1);
      near.fill(0);
      const X = (x / cell) | 0, Y = (y / cell) | 0;
      if (kind < 30) for (let b = Math.max(0, Y - 1); b <= Math.min(wide - 1, Y + 1); b++) for (let a = Math.max(0, X - 1); a <= Math.min(wide - 1, X + 1); a++) for (let j = heads[b * wide + a]; j >= 0; j = next[j]) {
        if (who[j * 4] !== kind) continue;
        const vj = s.words[j * 4], dx = (vj & 0xffff) * step - x, dy = (vj >>> 16) * step - y;
        near[who[j * 4 + 1]] += 1.6 / (1 + (dx * dx + dy * dy) / 500);
      }
      let best = 0, least = Infinity;
      for (let p = from; p < from + each; p++) {
        hash = (Math.imul(hash ^ (hash >>> 15), 2246822519) + 40503) >>> 0;
        const cost = 0.85 * Math.abs(p - from - age) + near[p] + 1.1 * (hash / 4294967296);
        if (cost < least) { least = cost; best = p; }
      }
      who[i * 4] = kind;
      who[i * 4 + 1] = best;
      used[best] = 1;
      if (kind >= 30) continue;
      next[i] = heads[Y * wide + X];
      heads[Y * wide + X] = i;
    }
    used.forEach((u, p) => u && wants.push(kind * 16 + p));
  }
  s.who = who;
  s.wants = wants;
  // Pictures of a tile are drawn at once, all species mingled: any first part of them looks like the whole.
  const last = s.runs.reduce((m, r) => (r.kind < FIRST_STONE ? r.first + r.count : m), 0), trees = s.runs.reduce((m, r) => (r.kind < 30 ? r.first + r.count : m), 0), all = new Uint32Array(last * 5);
  s.far = [trees, last - trees];
  // A number that looks drawn by lot, and the item: sorting them mingles the items.
  const keys = new Float64Array(last);
  for (let i = 0; i < last; i++) keys[i] = (Math.imul(s.words[i * 4] ^ (s.words[i * 4] >>> 13), 2654435761) >>> 0) * 2 ** 20 + i;
  keys.subarray(0, trees).sort();
  keys.subarray(trees).sort();
  s.farOf = Uint32Array.from(keys, (k) => k % 2 ** 20);
  s.farItems = all;
  s.places = NOT_YET;
  for (let o = 0; o < last; o++) { const i = s.farOf[o]; for (let c = 0; c < 4; c++) all[o * 5 + c] = s.words[i * 4 + c]; all[o * 5 + 4] = who[i * 4] | (who[i * 4 + 1] << 8); }
  gl.bindBuffer(gl.ARRAY_BUFFER, s.buf);
  gl.bufferSubData(gl.ARRAY_BUFFER, s.words.byteLength, all);
}
// displace.js puts plants on finer ground as it comes: it writes new heights in the items & sets their places to null. The
// items of the far pictures, which are a copy, follow.
const NOT_YET = {}; // places that nobody has asked for
function followGround(s) {
  s.places = NOT_YET;
  for (let o = 0; o < s.farOf.length; o++) s.farItems[o * 5 + 1] = s.words[s.farOf[o] * 4 + 1];
  gl.bindBuffer(gl.ARRAY_BUFFER, s.buf);
  gl.bufferSubData(gl.ARRAY_BUFFER, s.words.byteLength, s.farItems);
}

// Woods are dark below their tops: each item learns how much of the ground around lies under trees & how high these are.
// Two bytes left free by the server hold them.
function crowd(s, tileM) {
  s.crowded = true;
  const side = Math.max(3, Math.min(48, Math.round(tileM / 14))), cell = (tileM / side) ** 2;
  const cover = new Float32Array(side * side), high = new Float32Array(side * side), bytes = new Uint8Array(s.words.buffer);
  const spot = (i) => { const uv = s.words[i * 4]; return [((uv & 0xffff) / 65536) * side, ((uv >>> 16) / 65536) * side]; };
  let any = false;
  for (const { kind, first, count } of s.runs) {
    if (kind >= 30) continue;
    any = true;
    for (let i = first; i < first + count; i++) {
      const [x, y] = spot(i), k = (y | 0) * side + (x | 0), h = SIZE_OF[bytes[i * 16 + 9]], area = 3.14 * ((TreeGen.SPECIES[kind].wide?.[1] ?? 0.3) * h) ** 2;
      cover[k] += area;
      high[k] += area * h;
    }
  }
  if (!any) return;
  for (const { first, count } of s.runs) {
    for (let i = first; i < first + count; i++) {
      const [x, y] = spot(i);
      let area = 0, sum = 0, weight = 0;
      for (let b = Math.max(0, (y | 0) - 1); b <= Math.min(side - 1, (y | 0) + 1); b++) {
        for (let a = Math.max(0, (x | 0) - 1); a <= Math.min(side - 1, (x | 0) + 1); a++) {
          const w = Math.max(0, 1.5 - Math.abs(a + 0.5 - x)) * Math.max(0, 1.5 - Math.abs(b + 0.5 - y));
          area += w * cover[b * side + a];
          sum += w * high[b * side + a];
          weight += w;
        }
      }
      if (area <= 0) continue;
      bytes[i * 16 + 15] = Math.round(255 * (1 - Math.exp((-1.2 * area) / (weight * cell))));
      bytes[i * 16 + 11] = Math.max(0, Math.min(255, Math.round(Math.log2((sum / area) * 10) * 28)));
    }
  }
  gl.bindBuffer(gl.ARRAY_BUFFER, s.buf);
  gl.bufferSubData(gl.ARRAY_BUFFER, 0, s.words);
}

// Positions of the items counted from the middle of their tile, computed when it is first seen close
function placesOf(tile, mid, reliefExag) {
  const s = tile.entry.scatter;
  if (!s.places && s.who) followGround(s); // heights have changed: the far pictures follow too
  if (s.places && s.places !== NOT_YET && s.exag === reliefExag) return s.places;
  const n = s.words.length / 4;
  const heights = new Float32Array(s.words.buffer);
  const out = new Float32Array(n * 3);
  for (let i = 0; i < n; i++) {
    const uv = s.words[i * 4];
    const d = cubeToSphere(tile.face, tile.u0 + ((uv & 0xffff) / 65535) * tile.step, tile.v0 + ((uv >>> 16) / 65535) * tile.step);
    const lift = 1 + heights[i * 4 + 1] * reliefExag;
    for (let k = 0; k < 3; k++) out[i * 3 + k] = d[k] * lift - mid[k];
  }
  s.exag = reliefExag;
  return (s.places = out);
}

const isStone = (kind) => kind >= FIRST_STONE && kind < PICTURED;
const isGrass = (kind) => kind >= PICTURED;
const seenFrom = (kind) => (kind === GRASS ? 170 : kind === FLOWER ? 110 : kind >= FIRST_STONE ? 2600 : kind >= 30 ? 900 : 5200);
// Stones & grass are sorted by distance into steps, each drawn with the parts that are left there. Ends of the steps, in
// distances up to which nothing is left out, then for stones in sizes, by level of detail
const STEPS = [1.45, 2.3, 3.6, Infinity];
const STONE_STEPS = [5, 14, Infinity, Infinity];
const keepAt = (away, least) => Math.max(least, Math.min(1, away ** -FEWER));
const GRASS_LEAST = 0.09;
const nearBuf = gl.createBuffer();
const nearWords = STEPS.map(() => new Uint32Array(4 * 1024));

function pointItems(buf, start, stride = SCATTER_BYTES) {
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  gl.vertexAttribPointer(4, 2, gl.UNSIGNED_SHORT, true, stride, start);
  gl.vertexAttribPointer(5, 1, gl.FLOAT, false, stride, start + 4);
  gl.vertexAttribPointer(6, 4, gl.UNSIGNED_BYTE, true, stride, start + 8);
  gl.vertexAttribPointer(7, 4, gl.UNSIGNED_BYTE, true, stride, start + 12);
}

// Tiles with their middle & how far they are (m), the closest first. New ones are looked at a few at a time ("ready": only those that are done).
const shownAt = new Map(); // place of a tile: when its plants were last drawn
let awaited = false; // some tiles are still to be looked at
function tilesAround(tiles, cam, reliefExag, metre, ready = false) {
  const start = performance.now(), seen = [];
  for (const t of tiles) {
    const mid = cubeToSphere(t.face, t.u0 + 0.5 * t.step, t.v0 + 0.5 * t.step);
    // Closest corner or middle, with the height of the ground
    const lift = 1.0 + t.entry.maxH * reliefExag;
    let near = Infinity;
    for (const [u, v] of [[0.5, 0.5], [0, 0], [1, 0], [0, 1], [1, 1]]) {
      const c = cubeToSphere(t.face, t.u0 + u * t.step, t.v0 + v * t.step);
      near = Math.min(near, Math.hypot(c[0] * lift - cam.camPos[0], c[1] * lift - cam.camPos[1], c[2] * lift - cam.camPos[2]));
    }
    seen.push({ t, mid, near: Math.max(0, near - 0.45 * t.step) / metre });
  }
  seen.sort((a, b) => a.near - b.near);
  return seen.filter(({ t }) => {
    const s = t.entry.scatter, name = `${t.face}/${t.u0}/${t.v0}/${t.step}`;
    if (!s.who) {
      // At once where trees stood a moment ago: they do not blink when the ground is sculpted.
      const again = state.frameCounter - (shownAt.get(name) ?? -1e9) < 30;
      if ((!again && ready) || performance.now() - start > (again ? 25 : 2)) { awaited = true; return false; }
      // Else in two goes, not to hold up a picture
      const tileM = (t.step * 0.7854) / metre;
      if (!s.crowded) { crowd(s, tileM); if (!again) { awaited = true; return false; } }
      choose(s, tileM);
      t.entry.mark = undefined; // its plants may cast shadows from now on
    }
    if (!s.places) followGround(s);
    if (shownAt.size > 4000) shownAt.clear();
    shownAt.set(name, state.frameCounter);
    return true;
  });
}

const bindTo = (unit, kind, tex) => {
  gl.activeTexture(gl.TEXTURE0 + unit);
  gl.bindTexture(kind, tex);
};
// Units: 0 & 5 pictures, 1 rocks, 2 & 3 matter, bark or boughs, 4 kinds of rock or twigs, 6 colors of the ground, 7 species, 8 light, 9 plants
function startPlants({ program: p, loc: at }, viewProjRot, cam, reliefExag, metre) {
  gl.useProgram(p);
  gl.uniformMatrix4fv(at.uViewProjRot, false, viewProjRot);
  gl.uniform1f(at.uReliefScale, reliefExag);
  gl.uniform1f(at.uMetre, metre);
  gl.uniform3f(at.uLightDir, ...cam.lightDir);
  gl.uniform1f(at.uTime, (performance.now() / 1000) % 3600);
  if (plantPrograms.includes(p)) nearSun.lend(p);
  for (const [name, unit] of [["uLeaves", 0], ["uShots", 0], ["uRocks", 1], ["uMatColor", 2], ["uMatShape", 3], ["uKinds", 4], ["uLeafShape", 5], ["uShotShape", 5], ["uGround", 6], ["uLight", 8], ["uKnots", 9], ["uWho", 7], ["uTwigs", 4], ["uBarks", 2], ["uBarkShape", 3], ["uBoughs", 2], ["uBoughShape", 3]]) if (at[name]) gl.uniform1i(at[name], unit);
  if (at.uMatMean) gl.uniform3fv(at.uMatMean, materials.mean);
}
function settleTile(at, { t, mid }, cam, reliefExag) {
  gl.uniform1i(at.uFace, t.face);
  gl.uniform3f(at.uCenter, ...mid);
  gl.uniform3f(at.uFromCam, mid[0] - cam.camPos[0], mid[1] - cam.camPos[1], mid[2] - cam.camPos[2]);
  gl.uniform2f(at.uOrigin, t.u0, t.v0);
  gl.uniform1f(at.uStep, t.step);
  gl.uniform1f(at.uSteep, t.entry.light ? drawnSteepness(reliefExag) : 0.0);
  bindTo(1, gl.TEXTURE_2D, t.entry.rocks || noRocks);
  if (at.uKinds) bindTo(4, gl.TEXTURE_2D, t.entry.kinds || noKinds);
  bindTo(6, gl.TEXTURE_2D, t.entry.tex);
  bindTo(8, gl.TEXTURE_2D, t.entry.light || noRocks);
}
function settleKind(at, kind, metre, whole = false) {
  const m = models[kind - FIRST_STONE], far = seenFrom(kind);
  // Grass has no picture: it stays whole as far as it is seen.
  gl.uniform3f(at.uRange, whole || isGrass(kind) ? 1e9 : STONE_SIZES, (whole || isGrass(kind) ? far * 2 : STONE_M) * metre, far * metre);
  gl.uniform2f(at.uKeep, isGrass(kind) ? GRASS_FULL_M : 1, GRASS_LEAST);
  gl.uniform2f(at.uBall, m.middle, m.radius);
  gl.uniform1f(at.uLayer, kind - FIRST_STONE);
}

// Whole stones or patches of grass: the kinds for which `wanted` holds, those in view (`sight`) or in a shadow map (`holds`).
function drawModels(shader, wanted, seen, viewProjRot, cam, reliefExag, metre, { holds = null, sight = null }) {
  const { loc: at } = shader;
  startPlants(shader, viewProjRot, cam, reliefExag, metre);
  for (const s of seen) {
    let settled = false;
    const { words, runs } = s.t.entry.scatter;
    for (const { kind, first, count } of runs) {
      const reach = holds || isGrass(kind) ? seenFrom(kind) : STONE_M;
      if (!wanted(kind) || s.near > reach) continue;
      const places = placesOf(s.t, s.mid, reliefExag), from = [0, 1, 2].map((k) => s.mid[k] - cam.camPos[k]);
      const m = models[kind - FIRST_STONE], stony = isStone(kind), counts = STEPS.map(() => 0), found = [];
      for (let i = first; i < first + count; i++) {
        const x = places[i * 3] + from[0], y = places[i * 3 + 1] + from[1], z = places[i * 3 + 2] + from[2];
        const size = SIZE_OF[(words[i * 4 + 2] >>> 8) & 255];
        const limit = (holds || isGrass(kind) ? reach : Math.min(reach, size * STONE_SIZES)) * metre;
        const d2 = x * x + y * y + z * z;
        if (d2 > limit * limit) continue;
        if (sight) {
          // Behind the camera or beside the view, but for the crowns that reach into it
          const wide = (isGrass(kind) ? 2.5 : 1.4 * size) * metre, deep = x * cam.camFwd[0] + y * cam.camFwd[1] + z * cam.camFwd[2] + wide;
          if (deep < 0 || Math.abs(x * cam.camRight[0] + y * cam.camRight[1] + z * cam.camRight[2]) > deep * sight + wide) continue;
        }
        if (holds && !holds([x + cam.camPos[0], y + cam.camPos[1], z + cam.camPos[2]], 1.3 * size * metre)) continue;
        const away = Math.sqrt(d2) / metre / (stony ? size : GRASS_FULL_M);
        found.push({ i, away });
      }
      // The closest first: they hide the others, whose pixels are then never lit.
      if (sight && !isGrass(kind)) found.sort((a, b) => a.away - b.away);
      for (const { i, away } of found) {
        const step = (stony ? STONE_STEPS : STEPS).findIndex((end) => away < end), n = counts[step]++;
        if (nearWords[step].length < (n + 1) * 4) { const more = new Uint32Array(nearWords[step].length * 2); more.set(nearWords[step]); nearWords[step] = more; }
        for (let k = 0; k < 4; k++) nearWords[step][n * 4 + k] = words[i * 4 + k];
      }
      if (!counts.some(Boolean)) continue;
      if (!settled) { settleTile(at, s, cam, reliefExag); settled = true; }
      settleKind(at, kind, metre, Boolean(holds));
      counts.forEach((n, step) => {
        if (!n) return;
        const level = m.levels[Math.min(step, m.levels.length - 1)];
        gl.bindVertexArray(level.vao);
        gl.bindBuffer(gl.ARRAY_BUFFER, nearBuf);
        gl.bufferData(gl.ARRAY_BUFFER, nearWords[step], gl.STREAM_DRAW, 0, n * 4);
        pointItems(nearBuf, 0);
        gl.drawElementsInstanced(gl.TRIANGLES, step && !stony ? level.upTo(keepAt(STEPS[step - 1], GRASS_LEAST) * 1.06) : level.count, gl.UNSIGNED_SHORT, 0, n);
      });
    }
  }
  gl.activeTexture(gl.TEXTURE0);
}

function drawStonesFar(shader, seen, viewProjRot, cam, reliefExag, metre) {
  const { loc: at } = shader;
  startPlants(shader, viewProjRot, cam, reliefExag, metre);
  bindTo(0, gl.TEXTURE_2D_ARRAY, stoneAlbum.color);
  bindTo(5, gl.TEXTURE_2D_ARRAY, stoneAlbum.shape);
  gl.bindVertexArray(shotVao);
  for (const s of seen) {
    let settled = false;
    for (const { kind, first, count } of s.t.entry.scatter.runs) {
      if (!isStone(kind) || s.near > seenFrom(kind)) continue;
      if (!settled) { settleTile(at, s, cam, reliefExag); settled = true; }
      settleKind(at, kind, metre);
      pointItems(s.t.entry.scatter.buf, first * SCATTER_BYTES);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, Math.ceil(count * Math.max(0.5, Math.min(1.0, 1.25 - s.near / seenFrom(kind)))));
    }
  }
  gl.activeTexture(gl.TEXTURE0);
}

// ---------------- Plants ----------------
// Plants at about the same distance are drawn together, whatever their species: each step has a number of twigs & of pieces
// of wood that all its plants go through. Those that have fewer, or need fewer, skip the rest.
const STEP_GROWS = 1.38, STEP_COUNT = 13;
const stepEnd = (k) => fullSizes * STEP_GROWS ** (k - 1); // in heights; the first step is for what is right before the eye
const stepOf = (away) => (away <= fullSizes ? 1 : Math.min(STEP_COUNT - 1, 1 + Math.ceil(Math.log(away / fullSizes) / Math.log(STEP_GROWS))));
// How many plants stand at each distance around the camera, whichever way it looks: decides how fine they can be.
const CROWD_BINS = 40, CROWD_TWIGS = [300, 1200, 3500], crowdAt = new Float32Array(CROWD_BINS * 3);
const binOf = (away, twigs) => (twigs < 600 ? 0 : twigs < 2200 ? CROWD_BINS : 2 * CROWD_BINS) + (Math.max(0, Math.min(CROWD_BINS - 1, (Math.log2(Math.max(away, 0.1)) + 1) * 8)) | 0);
const nearby = new Map(); // tiles close to the camera, those out of view too: turning around changes nothing
let counted = 0;
function settleDetail(seen, cam, reliefExag, metre) {
  for (const s of seen) if (s.near < NEAR_M) nearby.set(s.t.entry, s);
  if (counted++ % 6) return glide();
  crowdAt.fill(0);
  const living = new Set(state.tileCache.values()); // a tile replaced by a new version stays "ready"
  for (const [entry, s] of nearby) {
    if (!living.has(entry) || entry.version !== state.view.version || entry.layer !== state.view.layer) { nearby.delete(entry); continue; }
    const { words, runs, who } = entry.scatter || {}, limit = (NEAR_M * metre) ** 2;
    let any = false;
    if (who && entry.state === "ready") {
      const places = placesOf(s.t, s.mid, reliefExag), [fx, fy, fz] = [0, 1, 2].map((k) => s.mid[k] - cam.camPos[k]);
      for (const { kind, first, count } of runs) {
        if (kind >= FIRST_STONE) continue;
        for (let i = first; i < first + count; i++) {
          const x = places[i * 3] + fx, y = places[i * 3 + 1] + fy, z = places[i * 3 + 2] + fz, d2 = x * x + y * y + z * z;
          if (d2 > limit) continue;
          any = true;
          const size = SIZE_OF[(words[i * 4 + 2] >>> 8) & 255], d = Math.sqrt(d2) / metre, { as } = grove.all[kind][who[i * 4 + 1]];
          if (as && d < Math.max(25, size * NEAR_SIZES)) crowdAt[binOf(d / size, as.made.cards)]++;
        }
      }
    }
    if (!any) nearby.delete(entry);
  }
  let best = FULL_SIZES[0];
  for (let full = FULL_SIZES[1]; full > FULL_SIZES[0]; full *= 0.94) {
    let sum = 0;
    for (let k = 0; k < crowdAt.length; k++) if (crowdAt[k]) sum += crowdAt[k] * Math.min(CROWD_TWIGS[(k / CROWD_BINS) | 0], twigsAt(2 ** (((k % CROWD_BINS) + 0.5) / 8 - 1), full));
    if (sum < TWIG_BUDGET) { best = full; break; }
  }
  wantedFull = best;
  glide();
}
let wantedFull = fullSizes;
function glide() { if (Math.abs(wantedFull / fullSizes - 1) > 0.02) fullSizes += (wantedFull - fullSizes) * 0.08; }
const CAST_COARSER = 2.0; // shadows blur the leaves: fewer & larger twigs cast them
const itemVao = (() => {
  const vao = gl.createVertexArray();
  gl.bindVertexArray(vao);
  for (let k = 2; k <= 8; k++) { gl.enableVertexAttribArray(k); gl.vertexAttribDivisor(k, 1); }
  gl.bindVertexArray(null);
  return vao;
})();
const itemBuf = gl.createBuffer();
const ITEM_WORDS = 12; // the item, what the plant brings along, a twig
let itemWords = new Uint32Array(ITEM_WORDS * 8192), itemCount = 0;
function takeItem(words, i, brings, twig) {
  if ((itemCount + 1) * ITEM_WORDS > itemWords.length) { const more = new Uint32Array(itemWords.length * 2); more.set(itemWords); itemWords = more; }
  const o = itemCount++ * ITEM_WORDS;
  itemWords[o] = words[i * 4]; itemWords[o + 1] = words[i * 4 + 1]; itemWords[o + 2] = words[i * 4 + 2]; itemWords[o + 3] = words[i * 4 + 3];
  for (let k = 0; k < 7; k++) itemWords[o + 4 + k] = brings[k];
  itemWords[o + 11] = twig;
}
function pointPlants(first) {
  const stride = ITEM_WORDS * 4, start = first * stride;
  pointItems(itemBuf, start, stride);
  gl.vertexAttribIPointer(3, 4, gl.UNSIGNED_INT, stride, start + 16);
  gl.vertexAttribIPointer(8, 3, gl.UNSIGNED_INT, stride, start + 32);
  gl.vertexAttribIPointer(2, 1, gl.UNSIGNED_INT, stride, start + 44);
}
// Heights of a view 1 deep, in pixels
const pixelsPerHeight = () => (GROWN * canvas.height) / (2 * Math.tan((21 * Math.PI) / 180));

// Plants close enough to be whole, sorted into draws: { s, step, first, count, twigs, pieces }, and twigs made of leaves
function sortPlants(seen, cam, reliefExag, metre, { holds = null, sight = null }) {
  const draws = [], leafy = [], coarser = holds ? CAST_COARSER : 1, pixels = pixelsPerHeight(), thin = thinnest(), buckets = Array.from({ length: STEP_COUNT }, () => []);
  itemCount = 0;
  for (const s of seen) {
    if (s.near > (holds ? 5200 : NEAR_M)) continue;
    const scatter = s.t.entry.scatter, { words, runs, who } = scatter, last = runs.reduce((n, r) => (r.kind < FIRST_STONE ? r.first + r.count : n), 0);
    if (!last) continue;
    const places = placesOf(s.t, s.mid, reliefExag), [fx, fy, fz] = [0, 1, 2].map((k) => s.mid[k] - cam.camPos[k]), [F, R] = [cam.camFwd, cam.camRight];
    for (const b of buckets) b.length = 0;
    const close = [];
    for (let i = 0; i < last; i++) {
      const x = places[i * 3] + fx, y = places[i * 3 + 1] + fy, z = places[i * 3 + 2] + fz, size = SIZE_OF[(words[i * 4 + 2] >>> 8) & 255], d2 = x * x + y * y + z * z;
      if (!holds) {
        const limit = Math.min(NEAR_M, Math.max(25, size * NEAR_SIZES)) * metre;
        if (d2 > limit * limit) continue;
        const t = grove.all[who[i * 4]][who[i * 4 + 1]];
        // Behind the camera or beside the view, but for the crowns that reach into it
        const wide = 1.35 * size * metre, deep = x * F[0] + y * F[1] + z * F[2] + wide;
        if (deep < 0 || Math.abs(x * R[0] + y * R[1] + z * R[2]) > deep * sight + wide) continue;
      } else if (!holds([x + cam.camPos[0], y + cam.camPos[1], z + cam.camPos[2]], 1.3 * size * metre)) continue;
      const t = grove.all[who[i * 4]][who[i * 4 + 1]];
      if (!t.as) continue; // a rough picture stands for it
      const d = Math.sqrt(d2) / metre, away = d / size;
      buckets[!holds && d < BARK_M && away < fullSizes ? 0 : stepOf(away * coarser)].push({ i, away, t });
      if (!holds && d < twigLeavesM() + 1.25 * size) close.push({ i, at: [x, y, z], size: size * GROWN, t });
    }
    buckets.forEach((all, step) => {
      if (!all.length) return;
      if (step < 3) all.sort((a, b) => a.away - b.away); // the closest first: they hide the others, whose pixels are then never lit
      const [few, more] = [1, FARTHER].map((k) => Math.ceil(1.06 * twigsAt(step > 1 ? stepEnd(step - 1) : fullSizes, fullSizes * k)) + 1), twigsOf = ({ t }) => { const { cards } = t.as.made; return whole[t.kind] ? cards : Math.min(cards, cards < FEW_CARDS ? more : few); };
      // All plants of a draw go through as many twigs, or pieces of wood: those with fewer are drawn apart once it is worth a draw.
      const share = (key, many, cost) => {
        for (const p of all) p.n = many(p);
        const list = all.slice().sort((a, b) => b.n - a.n);
        for (let k = 0; k < list.length && list[k].n > 0; ) {
          const most = list[k].n, first = itemCount;
          while (k < list.length && list[k].n > 0 && (list[k].n > 0.75 * most || (most - list[k].n) * (list.length - k) * cost < 3000)) takeItem(words, list[k].i, list[k++].t.brings, 0);
          draws.push({ s, step, first, count: itemCount - first, [key]: most });
        }
      };
      // Leaves hide most of the wood of a bush.
      share("pieces", ({ t, away }) => piecesAbove(t.as.made, ((t.kind < 30 ? 1 : 2) * thin * away * coarser) / pixels), 3);
      share("twigs", twigsOf, 1);
    });
    if (close.length) closeTwigs(s, close, words, metre, leafy, cam, sight);
  }
  gl.bindBuffer(gl.ARRAY_BUFFER, itemBuf);
  gl.bufferData(gl.ARRAY_BUFFER, itemWords, gl.STREAM_DRAW, 0, Math.max(1, itemCount) * ITEM_WORDS);
  return { draws, leafy };
}
// Twigs within reach of the eye, by species
function closeTwigs(s, close, words, metre, leafy, cam, sight) {
  const up = v3Norm(s.mid), axis = [[0, 0, -1], [0, 0, 1], [1, 0, 0], [1, 0, 0], [1, 0, 0], [-1, 0, 0]][s.t.face], t1 = v3Norm(v3Sub(axis, v3Scale(up, v3Dot(axis, up)))), t2 = v3Cross(up, t1);
  for (const { i, at, size, t } of close) {
    const { made } = t.as, turn = (words[i * 4 + 2] >>> 16) & 255, a = (turn / 255) * 6.2831853, c = Math.cos(a), sn = Math.sin(a), flip = turn & 1 ? -1 : 1, unit = size * metre;
    // The eye, counted in the axes of the plant
    const e = [v3Dot(at, t1), v3Dot(at, t2)], ex = (-(e[0] * c + e[1] * sn) / unit) * flip, ez = -(e[1] * c - e[0] * sn) / unit, ey = -v3Dot(at, up) / unit;
    // Out of reach of the whole crown
    const span = (made.wide + 0.12) * 1.2, near = twigLeavesM() / size;
    if (ex * ex + ez * ez > (span + near) ** 2 || ey > 1.1 + near) continue;
    made.spots ||= spotsOf(made);
    const { spots } = made, parts = grove.partsOf[leafOf[TreeGen.SPECIES[t.kind].leaf]], far = [];
    // The view, in the same axes
    const mine = (v) => { const x = v3Dot(v, t1), y = v3Dot(v, t2); return [(x * c + y * sn) * flip, v3Dot(v, up), y * c - x * sn]; }, F = mine(cam.camFwd), R = mine(cam.camRight), U = mine(cam.camUp), tall = 0.40;
    let first = itemCount;
    for (let k = 0; k < made.cards; k++) {
      const x = spots[k * 4] - ex, y = spots[k * 4 + 1] - ey, z = spots[k * 4 + 2] - ez, slack = spots[k * 4 + 3], d = x * x + y * y + z * z;
      if (d > (near + slack) ** 2) continue;
      const deep = x * F[0] + y * F[1] + z * F[2] + slack * 1.4;
      if (deep < 0 || Math.abs(x * R[0] + y * R[1] + z * R[2]) > deep * sight + slack || Math.abs(x * U[0] + y * U[1] + z * U[2]) > deep * tall + slack) continue;
      if (d < (TWIG_FOLDS_M / size + slack) ** 2) takeItem(words, i, t.brings, k); else far.push(k);
    }
    if (itemCount > first) leafy.push({ s, first, count: itemCount - first, parts, folded: true });
    first = itemCount;
    for (const k of far) takeItem(words, i, t.brings, k);
    if (far.length) leafy.push({ s, first, count: far.length, parts, folded: false });
  }
}
// Middles of the twigs, and how far from there they may be drawn: their limbs are turned a little on each tree.
const spotsOf = (made) => {
  const { data } = made, from = data[0] * 4, out = new Float32Array(made.cards * 4), s16 = (v) => (((v << 16) >> 16) * TreeGen.REACH) / 32767;
  for (let k = 0; k < made.cards; k++) { const o = from + k * 8; out[k * 4] = s16(data[o]); out[k * 4 + 1] = s16(data[o] >>> 16); out[k * 4 + 2] = s16(data[o + 1]); out[k * 4 + 3] = 0.6 * (data[o + 1] >>> 16) * (0.5 / 65535) + 0.09 * Math.hypot(out[k * 4], out[k * 4 + 2]) + 0.02; }
  return out;
};

// The formulas of LIGHT_GLSL, for the place of the camera
function skyNow(high) {
  const h = Math.max(high, 0), k = Math.max(high, -0.105), x = k / (k + 0.3), rise = (a, b, v) => { const t = clamp01((v - a) / (b - a)); return t * t * (3 - 2 * t); }, curve = (c) => Math.exp(c.reduceRight((sum, v) => sum * x + v, 0));
  const beam = [[0.1189, 0.014, 6], [0.1874, 0.022, 11], [0.3329, 0.010, 2]].map(([thick, low, fall]) => 1.2 * Math.exp(-thick / (h + low * Math.exp(-fall * h))) * rise(-0.0047, 0.0047, high));
  const above = [[-4.562, 7.099, -6.465, -2.717, 5.966], [-4.601, 7.545, -6.171, -3.169, 5.979], [-4.418, 7.199, -4.840, -2.524, 4.342]].map((c) => rise(-0.16, -0.10, high) * curve(c));
  const below = [0.20, 0.19, 0.17].map((v, c) => v * (beam[c] * h + above[c]));
  const sunny = [[0.521, 2.958, 0.751, -11.261, 0.966, 3.810], [0.035, 1.878, 4.376, -9.369, -9.367, 11.085], [-0.412, 0.429, 4.594, -2.733, -10.234, 6.132]].map((c, i) => above[i] * curve(c) + 0.5 * below[i]);
  const dim = [[-0.594, -0.034, -0.594], [-0.542, 0.383, -0.930], [-0.627, 0.489, -0.739]].map((c, i) => above[i] * curve(c) + 0.5 * below[i]);
  return [...beam, ...sunny, ...dim, ...above, ...below];
}

const metreNow = () => 1 / (state.params.planet.radius_km * 1000);
function startGrove(shader, viewProjRot, cam, reliefExag, metre, cast) {
  const { loc: at } = shader;
  startPlants(shader, viewProjRot, cam, reliefExag, metre);
  bindTo(9, gl.TEXTURE_2D, grove.knots);
  bindTo(7, gl.TEXTURE_2D, grove.who);
  bindTo(4, gl.TEXTURE_2D, grove.twigs);
  gl.uniform1f(at.uCast, cast ? CAST_COARSER : 1);
  gl.uniform1f(at.uSway, 0.006);
  if (at.uFull) gl.uniform1f(at.uFull, fullSizes);
  if (at.uDay) gl.uniform3fv(at.uDay, skyNow(v3Dot(v3Norm(cam.camPos), cam.lightDir)));
  if (at.uCut) gl.uniform1f(at.uCut, QUALITY ? 0.05 : 0.5);
  gl.uniform3f(at.uRange, cast ? 1e9 : NEAR_SIZES, (cast ? 1e9 : NEAR_M) * metre, (cast ? 1e9 : 5200) * metre);
  if (at.uPixels) gl.uniform1f(at.uPixels, pixelsPerHeight());
  if (at.uThin) gl.uniform1f(at.uThin, thinnest());
  if (at.uLeavesM) gl.uniform1f(at.uLeavesM, twigLeavesM());
}
function drawPlants(programs, { draws, leafy }, viewProjRot, cam, reliefExag, metre, cast) {
  const { wood, twig, leaves } = programs;
  if (!draws.length) return false;
  const run = (shader, list, draw) => {
    const { loc: at } = shader;
    let tile = null;
    for (const d of list) {
      if (d.s !== tile) { settleTile(at, d.s, cam, reliefExag); tile = d.s; }
      draw(at, d);
    }
  };
  const elements = (order, pieces, count, from = 0) => { gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, order.buf); gl.drawElementsInstanced(gl.TRIANGLES, pieces * order.each, order.type, from, count); };
  gl.bindVertexArray(itemVao);
  // 1. Wood, which hides what lies behind at little cost
  startGrove(wood, viewProjRot, cam, reliefExag, metre, cast);
  bindTo(2, gl.TEXTURE_2D_ARRAY, barkAlbum.color);
  bindTo(3, gl.TEXTURE_2D_ARRAY, barkAlbum.shape);
  run(wood, draws, (at, d) => {
    if (!d.pieces) return;
    pointPlants(d.first);
    let skipped = 0;
    if (!d.step) { // stout pieces, with the relief of their bark
      skipped = Math.min(FINE_PIECES, d.pieces);
      gl.uniform3i(at.uTube, orders.bark.sides, orders.bark.rings, 0);
      elements(orders.bark, skipped, d.count);
    }
    // The thinner, the fewer sides
    const round = cast || d.step > 4 ? 0 : [260, 180, 120, 80, 50][d.step], stout = cast || !d.step || d.step > 5 ? 0 : 24;
    for (const [order, end] of [[orders.stout, skipped + stout], [orders.round, skipped + stout + round], [orders.rough, d.step < 2 ? 900 : 0], [orders.thin, Math.min(6000, d.pieces)]]) {
      const many = Math.min(end, d.pieces) - skipped;
      if (many <= 0) continue;
      gl.uniform3i(at.uTube, order.sides, order.rings, skipped);
      elements(order, many, d.count);
      skipped += many;
    }
  });
  // 2. Leaves right before the eye
  if (leaves && leafy.length) {
    startGrove(leaves, viewProjRot, cam, reliefExag, metre, cast);
    bindTo(0, gl.TEXTURE_2D_ARRAY, grove.blades.color);
    bindTo(5, gl.TEXTURE_2D_ARRAY, grove.blades.shape);
    run(leaves, leafy, (at, d) => {
      const order = d.folded ? orders.bent : orders.flat;
      gl.uniform1i(at.uCorners, order.corners);
      pointPlants(d.first);
      elements(order, d.parts, d.count);
    });
  }
  // 3. Pictures of twigs
  startGrove(twig, viewProjRot, cam, reliefExag, metre, cast);
  bindTo(0, gl.TEXTURE_2D_ARRAY, grove.leaves.color);
  bindTo(5, gl.TEXTURE_2D_ARRAY, grove.leaves.shape);
  bindTo(2, gl.TEXTURE_2D_ARRAY, grove.boughs.color);
  bindTo(3, gl.TEXTURE_2D_ARRAY, grove.boughs.shape);
  run(twig, draws, (at, d) => {
    if (!d.twigs) return;
    const order = d.step ? orders.flat : orders.bent;
    gl.uniform1i(at.uCorners, order.corners);
    pointPlants(d.first);
    elements(order, Math.min(5600, d.twigs), d.count);
  });
  gl.bindVertexArray(null);
  gl.activeTexture(gl.TEXTURE0);
  return true;
}
function drawPlantsFar(shader, seen, viewProjRot, cam, reliefExag, metre, cast) {
  const { loc: at } = shader;
  startGrove(shader, viewProjRot, cam, reliefExag, metre, false);
  bindTo(0, gl.TEXTURE_2D_ARRAY, grove.shots.color);
  bindTo(5, gl.TEXTURE_2D_ARRAY, grove.shots.shape);
  gl.bindVertexArray(shotVao);
  gl.enableVertexAttribArray(3);
  gl.vertexAttribDivisor(3, 1);
  for (const s of seen) {
    const { far, buf, words } = s.t.entry.scatter;
    let settled = false, first = 0;
    far.forEach((count, bushes) => {
      const reach = bushes ? 900 : 5200, start = words.byteLength + first * 20;
      first += count;
      if (!count || s.near > reach) return;
      if (!settled) { settleTile(at, s, cam, reliefExag); settled = true; }
      gl.uniform3f(at.uRange, NEAR_SIZES, NEAR_M * metre, reach * metre);
      pointItems(buf, start, 20);
      gl.vertexAttribIPointer(3, 4, gl.UNSIGNED_BYTE, 20, start + 16);
      // Far away, half of them are enough to look like a wood.
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, Math.ceil(count * Math.max(0.42, Math.min(1.0, 1.12 - s.near / reach))));
    });
  }
  gl.disableVertexAttribArray(3);
  gl.bindVertexArray(null);
  gl.activeTexture(gl.TEXTURE0);
}

let toldAt = -1, markedAt = 0;
function drawScatter(tiles, viewProjRot, cam, reliefExag) {
  if (!tiles.length || !state.showPlants) return;
  awaited = false;
  const metre = metreNow(), seen = tilesAround(tiles, cam, reliefExag, metre), sight = Math.tan((21 * Math.PI) / 180) * Math.max(1, canvas.width / Math.max(1, canvas.height)) * 1.02;
  for (const s of seen) for (const w of s.t.entry.scatter.wants) if (s.near < seenFrom(w >> 4)) grove.want(w >> 4, w & 15, s.near);
  // Maps of shadows are kept from picture to picture: those that hold plants still growing are made again once these are there.
  if (toldAt !== grove.version && state.frameCounter - markedAt > 25) { toldAt = grove.version; markedAt = state.frameCounter; for (const { entry } of tiles) entry.mark = undefined; }
  gl.disable(gl.CULL_FACE);
  gl.enable(gl.SAMPLE_ALPHA_TO_COVERAGE);
  // Colors replace what lies behind, and the canvas becomes opaque wherever a tree stands.
  gl.enable(gl.BLEND);
  gl.blendFuncSeparate(gl.ONE, gl.ZERO, gl.ONE, gl.ONE);

  // 1. What is whole around the camera
  bindTo(2, gl.TEXTURE_2D_ARRAY, materials.color);
  bindTo(3, gl.TEXTURE_2D_ARRAY, materials.shape);
  settleDetail(seen, cam, reliefExag, metre);
  const plants = sortPlants(seen, cam, reliefExag, metre, { sight });
  drawModels(stoneProgram, isStone, seen, viewProjRot, cam, reliefExag, metre, { sight });
  drawPlants({ wood: woodProgram, twig: twigProgram, leaves: leavesProgram }, plants, viewProjRot, cam, reliefExag, metre, false);
  bindTo(0, gl.TEXTURE_2D_ARRAY, meadowAlbum.color);
  bindTo(5, gl.TEXTURE_2D_ARRAY, meadowAlbum.shape);
  drawModels(grassProgram, isGrass, seen, viewProjRot, cam, reliefExag, metre, { sight });

  // 2. Pictures of the others
  drawPlantsFar(shotProgram, seen, viewProjRot, cam, reliefExag, metre);
  drawStonesFar(stoneShotProgram, seen, viewProjRot, cam, reliefExag, metre);
  gl.disable(gl.BLEND);
  gl.disable(gl.SAMPLE_ALPHA_TO_COVERAGE);
  gl.enable(gl.CULL_FACE);
  gl.activeTexture(gl.TEXTURE0);
}

// Plants & stones drawn into the depth of a shadow map. `look` belongs to the light, for positions counted from the camera;
// `holds(place, radius)` tells what matters to the map; `whole` asks for the plants themselves instead of their pictures.
// Returns whether some of what it drew moves with the wind.
function castPlants(tiles, look, cam, reliefExag, { whole, holds }) {
  if (!tiles.length) return false;
  const metre = metreNow(), inside = tilesAround(tiles, cam, reliefExag, metre, true).filter(({ t, mid }) => holds(
    v3Scale(mid, 1 + 0.5 * (t.entry.minH + t.entry.maxH) * reliefExag), 0.75 * t.step + 0.6 * (t.entry.maxH - t.entry.minH) * reliefExag + 40 * metre));
  if (whole) {
    drawModels(stoneCaster, isStone, inside, look, cam, reliefExag, metre, { holds });
    return drawPlants({ wood: woodCaster, twig: twigCaster }, sortPlants(inside, cam, reliefExag, metre, { holds }), look, cam, reliefExag, metre, true);
  }
  drawPlantsFar(shotCaster, inside, look, cam, reliefExag, metre, true);
  drawStonesFar(stoneShotCaster, inside, look, cam, reliefExag, metre);
  return false;
}
