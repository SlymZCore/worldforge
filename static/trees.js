// WorldForge — trees, bushes, stones & grass standing on the ground.
// Loaded after app.js & render.js, whose state, camera & helpers it uses. The server says what grows where (see
// crates/world-render/src/flora.rs); every species is modelled here once, with a trunk, limbs, twigs &
// hundreds of sprays of leaves, fewer & larger ones as one moves away. The others are drawn from pictures
// taken all around, which keep the sides, the depth & the color of the leaves: the sun of the day lights both alike.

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
const mix3 = (a, b, t) => [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)];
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
const LEAF_PX = QUALITY === 2 ? 512 : 256;
const FOLIAGE = {
  oak: [64, 76, 48], beech: [67, 82, 50], maple: [70, 82, 51], birch: [78, 91, 58], willow: [94, 106, 74],
  olive: [106, 112, 92], laurel: [52, 70, 42], acacia: [82, 96, 62], bamboo: [94, 110, 62], fern: [70, 94, 48],
  spruce: [60, 77, 53], pine: [68, 82, 57], larch: [92, 105, 62], cypress: [52, 66, 45], palm: [78, 94, 54],
  yucca: [94, 103, 78], bush: [77, 90, 54], heath: [92, 88, 64], sage: [120, 124, 105], teak: [80, 97, 54],
  grass: [150, 150, 122], bloom: [100, 114, 68],
};
const BARKS = ["barkRough", "barkSmooth", "barkBirch", "barkPalm", "cactus"];
const LAYERS = [...Object.keys(FOLIAGE), ...BARKS];
const layerOf = Object.fromEntries(LAYERS.map((name, i) => [name, i]));
const FIRST_BARK = layerOf.barkRough;
const NO_PICTURE = 255; // stones

// Strokes of a picture of leaves, from the back to the front. The spray grows from the middle of the lower edge.
const STROKE = 16;
const [LEAF, NEEDLE, TWIG, BLADE] = [0, 1, 2, 3];
class Spray {
  constructor(name, rnd) {
    this.rnd = rnd;
    this.color = linear(FOLIAGE[name]);
    this.strokes = [];
  }
  stroke(z, x, y, angle, len, half, { shape = LEAF, lobes = 0, deep = 0, bend = 0, thin = 0.8, tilt = 0.5, color = null } = {}) {
    const { rnd } = this, t = rnd();
    // Those at the back get less light; young leaves are lighter & more yellow.
    const deepness = shape === TWIG ? 1 : 0.55 + 0.5 * clamp01(z);
    const c = color || this.color.map((v, k) => v * (0.72 + 0.56 * t) * mix(1, [1.10, 1.03, 0.82][k], t * t));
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
  // Leaves in turn on both sides of a stem, and one at its end
  leaves(at, len, { size, wide, first = 0.1, gap = 0.48, open = 0.95, oval = true, ...style }) {
    const { rnd } = this, n = Math.max(2, Math.round((len * (1 - first)) / (size * gap)));
    for (let k = 0; k <= n; k++) {
      const [x, y, a] = at(first + ((1 - first) * k) / n), side = k % 2 ? 1 : -1, l = size * (0.7 + 0.5 * rnd());
      // Within an oval: the edges of the picture must not show.
      if (oval && ((x - 0.5) / 0.44) ** 2 + ((y - 0.50) / 0.45) ** 2 > 0.8 + 0.2 * rnd()) continue;
      this.stroke(rnd(), x, y, a + (k === n ? 0 : side * open * (0.7 + 0.6 * rnd())), l, l * wide * (0.42 + 0.14 * rnd()), { bend: (rnd() - 0.5) * 0.3, ...style });
    }
  }
  // Twigs that part from a middle one & part again, all within an oval
  branch({ twigs = 11, droop = 0, ...leaf }) {
    const { rnd } = this, main = this.stem([0.5, 0], 0, 0.86, (rnd() - 0.5) * 0.3, 0.005);
    this.leaves(main, 0.9, { ...leaf, first: 0.35 });
    for (let i = 0; i < twigs; i++) {
      const t = 0.06 + (0.80 * i) / twigs, [x, y, a] = main(t), side = i % 2 ? 1 : -1;
      const angle = a + side * (1.12 - 0.5 * t + 0.25 * (rnd() - 0.5));
      const reach = 0.47 * Math.sqrt(Math.max(0.04, 1 - ((y + 0.16 - 0.52) / 0.56) ** 2)) * (0.70 + 0.22 * rnd());
      const len = Math.min(reach / Math.max(0.35, Math.abs(Math.sin(angle))), 0.62);
      const second = this.stem([x, y], angle, len, -side * 0.45 + droop * side, 0.0035);
      this.leaves(second, len, leaf);
      for (let j = 0; j < 4; j++) {
        const s = 0.22 + 0.19 * j, [u, v, b] = second(s), l = len * 0.42 * (1 - 0.6 * s) + 0.05;
        this.leaves(this.stem([u, v], b + (j % 2 ? 1 : -1) * (0.75 + 0.3 * rnd()), l, 0.2, 0.002), l, leaf);
      }
    }
  }
  needles(x, y, angle, count, len, spread, half = 0.0016) {
    for (let i = 0; i < count; i++) this.stroke(this.rnd(), x, y, angle + (this.rnd() - 0.5) * 2 * spread, len * (0.7 + 0.5 * this.rnd()), half, { shape: NEEDLE, thin: 0.25, bend: (this.rnd() - 0.5) * 0.2 });
  }
}

const SPRAYS = {
  oak: (s) => s.branch({ size: 0.062, wide: 0.62, lobes: 4, deep: 0.42 }),
  beech: (s) => s.branch({ size: 0.052, wide: 0.66, twigs: 13 }),
  maple: (s) => s.branch({ size: 0.066, wide: 0.95, lobes: 2.5, deep: 0.5 }),
  birch: (s) => s.branch({ size: 0.036, wide: 0.78, twigs: 14, gap: 0.7, droop: 0.25 }),
  teak: (s) => s.branch({ size: 0.12, wide: 0.62, twigs: 9 }),
  laurel: (s) => s.branch({ size: 0.078, wide: 0.42, twigs: 11, gap: 0.42, thin: 0.45 }),
  olive: (s) => s.branch({ size: 0.052, wide: 0.26, twigs: 14, gap: 0.34, thin: 0.35 }),
  bush: (s) => s.branch({ size: 0.044, wide: 0.62, twigs: 13 }),
  sage: (s) => s.branch({ size: 0.034, wide: 0.40, twigs: 16, gap: 0.45, thin: 0.4 }),
  bamboo: (s) => s.branch({ size: 0.13, wide: 0.17, twigs: 12, gap: 0.24, droop: 0.5 }),
  acacia: (s) => {
    // Leaves made of two rows of leaflets
    const { rnd } = s, main = s.stem([0.5, 0], 0, 0.9, 0.2, 0.005);
    for (let i = 0; i < 46; i++) {
      const t = 0.12 + 0.88 * rnd(), [x, y, a] = main(t), b = a + (i % 2 ? 1 : -1) * (0.5 + 0.8 * rnd()), l = 0.12 + 0.30 * Math.sqrt(1 - t * 0.8) * rnd();
      const leaf = s.stem([x, y], b, l, 0.3 * (rnd() - 0.5), 0.0018, [0.08, 0.085, 0.035]);
      for (let k = 2; k < 18; k++) for (const side of [1, -1]) { const [u, v, c] = leaf(k / 17); s.stroke(rnd(), u, v, c + side * 1.2, 0.026, 0.0048); }
    }
  },
  willow: (s) => {
    for (let i = 0; i < 15; i++) {
      const l = 0.70 + 0.28 * s.rnd(), at = s.stem([0.07 + 0.86 * (i / 14), 0], 0.05 * (s.rnd() - 0.5), l, 0.16 * (s.rnd() - 0.5), 0.0022, [0.17, 0.15, 0.06]);
      s.leaves(at, l, { size: 0.062, wide: 0.17, gap: 0.30, open: 0.5, first: 0.02, oval: false });
    }
  },
  fern: (s) => {
    const at = s.stem([0.5, 0], 0, 0.98, 0, 0.005, [0.10, 0.12, 0.04]);
    for (let k = 0; k < 40; k++) {
      const t = 0.08 + (0.92 * k) / 40, l = 0.42 * Math.sin(Math.PI * Math.min(1, 0.22 + 0.78 * t)) ** 0.9 + 0.012, [x, y] = at(t), side = k % 2 ? 1 : -1;
      const rib = s.stem([x, y], side * (1.30 - 0.4 * t), l, -side * 0.25, 0.0014, [0.09, 0.12, 0.04]), n = Math.max(3, Math.round(l / 0.011));
      for (let j = 0; j < n; j++) for (const w of [1, -1]) { const [u, v, a] = rib(j / n); s.stroke(0.3 + 0.7 * s.rnd(), u, v, a + w * 1.15, (0.030 * (1 - j / n) + 0.007) * (0.8 + 0.3 * s.rnd()), 0.0058, { tilt: 0.35, bend: -w * 0.2 }); }
    }
  },
  palm: (s) => {
    const at = s.stem([0.5, 0], 0, 0.98, 0, 0.008, [0.17, 0.17, 0.07]);
    for (let k = 0; k < 96; k++) {
      const t = 0.10 + (0.90 * k) / 96, [x, y] = at(t), side = k % 2 ? 1 : -1;
      s.stroke(0.4 + 0.6 * s.rnd(), x, y, side * (1.0 - 0.45 * t + 0.1 * s.rnd()), 0.53 * Math.sin(Math.PI * Math.min(1, 0.14 + 0.80 * t)) ** 0.7, 0.0078, { shape: BLADE, bend: side * 0.18 * s.rnd(), thin: 0.5, tilt: 0.45 });
    }
  },
  spruce: (s) => {
    // A flat bough: side shoots along the middle one, all bristling with needles
    const shoot = (from, angle, len, bend) => {
      const at = s.stem(from, angle, len, bend, 0.003), n = Math.ceil(len / 0.0085);
      for (let k = 0; k <= n; k++) { const [x, y, a] = at(k / n); for (const side of [1, -1]) s.needles(x, y, a + side * 0.75, 1, 0.034, 0.35, 0.0019); }
      s.needles(...at(1), 5, 0.032, 0.6);
      return at;
    };
    const main = shoot([0.5, 0], 0, 0.94, 0.1);
    for (let k = 0; k < 24; k++) {
      const t = 0.05 + (0.87 * k) / 24, side = k % 2 ? 1 : -1, [x, y, a] = main(t), l = (0.50 * (1 - 0.80 * t) + 0.03) * (0.78 + 0.3 * s.rnd());
      const second = shoot([x, y], a + side * (1.0 - 0.25 * t), l, -side * 0.35);
      for (let j = 0; j < Math.floor(l / 0.09); j++) { const [u, v, b] = second(0.25 + j * 0.2); shoot([u, v], b + (j % 2 ? 1 : -1) * 0.8, l * 0.30, 0); }
    }
  },
  larch: (s) => {
    const main = s.stem([0.5, 0], 0, 0.93, 0.1, 0.005);
    for (let i = 0; i < 16; i++) {
      const t = 0.05 + (0.9 * i) / 16, side = i % 2 ? 1 : -1, [x, y, a] = main(t), l = 0.46 * (1 - 0.65 * t) * (0.75 + 0.3 * s.rnd());
      const at = s.stem([x, y], a + side * 1.05, l, -side * 0.3, 0.003);
      for (let k = 1; k <= l / 0.022; k++) s.needles(...at((k * 0.022) / l), 13, 0.024, 1.9);
    }
  },
  pine: (s) => {
    const main = s.stem([0.5, 0], 0, 0.80, 0.2, 0.007), tuft = (at, l) => { for (let k = 0; k < 6; k++) s.needles(...at(1 - (k * 0.02) / l), 13, 0.062, 1.15 - 0.1 * k, 0.0018); };
    tuft(main, 0.8);
    for (let i = 0; i < 17; i++) {
      const t = 0.12 + 0.05 * i, side = i % 2 ? 1 : -1, [x, y, a] = main(t), l = 0.40 * (1.05 - 0.6 * t) * (0.7 + 0.4 * s.rnd());
      const at = s.stem([x, y], a + side * (0.95 + 0.3 * s.rnd()), l, -side * 0.7, 0.004);
      tuft(at, l);
      for (const j of [0.35, 0.6, 0.8]) { const [u, v, b] = at(j); tuft(s.stem([u, v], b + (s.rnd() - 0.5) * 2.4, 0.10, 0, 0.003), 0.10); }
    }
  },
  yucca: (s) => { for (let i = 0; i < 90; i++) s.stroke(s.rnd(), 0.5, 0.34, (s.rnd() - 0.5) * 5.4, 0.40 + 0.22 * s.rnd(), 0.0125, { shape: BLADE, thin: 0.15, tilt: 0.6 }); },
  cypress: (s) => {
    for (let i = 0; i < 620; i++) {
      const y = 0.02 + 0.86 * s.rnd(), x = (s.rnd() - 0.5) * 0.92 * Math.min(1, (1.03 - y) * 2.2) * Math.min(1, 0.35 + y * 2);
      s.needles(0.5 + x, y, x * 0.9, 5, 0.075, 0.45, 0.0032);
    }
  },
  heath: (s) => {
    for (let i = 0; i < 30; i++) {
      const l = 0.55 + 0.40 * s.rnd(), at = s.stem([0.5 + (s.rnd() - 0.5) * 0.3, 0], (i / 29 - 0.5) * 1.5, l, 0.2 * (s.rnd() - 0.5), 0.0028);
      for (let k = 8; k < 32; k++) s.needles(...at(k / 32), 5, 0.026, 1.3);
      for (let k = 0; k < 9; k++) { const [x, y] = at(0.72 + 0.032 * k); s.stroke(1, x + 0.012 * (s.rnd() - 0.5), y, s.rnd() * 6, 0.022, 0.0065, { color: i % 3 ? [0.22, 0.095, 0.16] : [0.30, 0.17, 0.23] }); }
    }
  },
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
  float reach = aForm.x * 1.1 + abs(aTilt.z) * aPlace.w + 1.5 / uPx;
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
    float vein = 1.0 - smoothstep(0.0, 0.07, x), ribs = cos((b * 8.0 - x * 1.4) * 6.2832);
    slope = vec2(sign(across) * 0.32 + across * 0.35, 0.45 * (k - 0.5) + 0.08 * ribs);
    light = 1.0 + 0.30 * vein + 0.07 * ribs - 0.16 * x;
    thin *= 1.0 - 0.6 * vein;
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

// Bark goes around the trunk & along it without a seam: its noise repeats.
const BARK_PAINTER = (kind) => `#version 300 es
precision highp float;
precision highp int;
in vec2 vUV;
const int uKind = ${kind};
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
float high(vec2 p) {
  if (uKind == 0) {
    // Long ridges that part & meet again, cracked across here and there
    vec2 q = p + vec2(0.05, 0.0) * (fbm(p, vec2(4.0, 5.0), 1.0) - 0.5) + vec2(0.014, 0.0) * (fbm(p, vec2(14.0, 22.0), 7.0) - 0.5);
    float a = abs(noise(q, vec2(18.0, 3.0), 11.0) - 0.5), b = abs(noise(q, vec2(34.0, 7.0), 31.0) - 0.5);
    float ridge = smoothstep(0.0, 0.20, a) * 0.62 + smoothstep(0.0, 0.18, b) * 0.38;
    return ridge * (0.62 + 0.60 * fbm(p, vec2(30.0, 20.0), 17.0)) * (0.75 + 0.25 * smoothstep(0.0, 0.12, abs(noise(p, vec2(9.0, 26.0), 51.0) - 0.5)));
  }
  if (uKind == 1) return 0.45 + 0.30 * fbm(p, vec2(4.0, 14.0), 3.0) + 0.16 * noise(p, vec2(12.0, 70.0), 8.0) - 0.18 * smoothstep(0.72, 0.85, noise(p, vec2(26.0, 60.0), 21.0));
  if (uKind == 2) return 0.55 + 0.12 * fbm(p, vec2(4.0, 26.0), 3.0) - 0.22 * smoothstep(0.70, 0.80, noise(p, vec2(9.0, 52.0), 21.0)) - 0.3 * smoothstep(0.62, 0.72, fbm(p, vec2(4.0, 5.0), 41.0)) * fbm(p, vec2(20.0, 20.0), 45.0);
  if (uKind == 3) { float r = p.y * 12.0 + 0.5 * noise(p, vec2(5.0, 3.0), 3.0); return 0.25 + 0.6 * pow(fract(r), 0.7) * (0.7 + 0.4 * fbm(p, vec2(30.0, 6.0), 7.0)); }
  return pow(abs(sin(p.x * 25.1327)), 0.7) * 0.9 + 0.06 * fbm(p, vec2(16.0, 16.0), 3.0);
}
void main() {
  float h = high(vUV);
  vec2 slope = -2.0 * vec2(dFdx(h), dFdy(h)) * (uKind == 0 ? 9.0 : uKind == 3 ? 6.0 : uKind == 4 ? 7.0 : 5.0) * ${LEAF_PX}.0 / 512.0;
  float n = fbm(vUV, vec2(5.0, 5.0), 61.0), fine = fbm(vUV, vec2(40.0, 24.0), 71.0);
  vec3 c; float open = smoothstep(-0.35, 0.6, h);
  if (uKind == 0) {
    c = mix(vec3(0.040, 0.032, 0.025), mix(vec3(0.098, 0.080, 0.062), vec3(0.140, 0.128, 0.110), n), smoothstep(0.05, 0.75, h)) * (0.7 + 0.6 * fine);
    c = mix(c, vec3(0.085, 0.105, 0.045), 0.55 * smoothstep(0.52, 0.72, fbm(vUV, vec2(7.0, 5.0), 81.0)) * h);
  } else if (uKind == 1) {
    c = mix(vec3(0.080, 0.075, 0.064), vec3(0.155, 0.148, 0.130), smoothstep(0.3, 0.75, h)) * (0.8 + 0.4 * fine);
    c = mix(c, vec3(0.20, 0.21, 0.18), 0.4 * smoothstep(0.55, 0.62, fbm(vUV, vec2(6.0, 6.0), 91.0)));
    c = mix(c, vec3(0.110, 0.130, 0.060), 0.5 * smoothstep(0.52, 0.75, fbm(vUV, vec2(5.0, 4.0), 81.0)));
  } else if (uKind == 2) {
    c = mix(vec3(0.045, 0.040, 0.036), mix(vec3(0.52, 0.47, 0.41), vec3(0.66, 0.64, 0.60), n), smoothstep(0.33, 0.50, h));
  } else if (uKind == 3) {
    c = mix(vec3(0.050, 0.040, 0.030), vec3(0.230, 0.200, 0.160), h) * (0.7 + 0.6 * fine);
  } else {
    c = mix(vec3(0.030, 0.055, 0.022), vec3(0.105, 0.150, 0.065), h);
    // Clusters of spines on the ribs
    vec2 q = vec2(fract(vUV.x * 8.0) - 0.5, fract(vUV.y * 18.0) - 0.5);
    float spines = 1.0 - smoothstep(0.05, 0.16, length(q * vec2(1.0, 0.7)) + 0.08 * fine);
    c = mix(c, vec3(0.42, 0.37, 0.27), 0.8 * spines);
    open = 0.5 + 0.5 * h;
  }
  outColor = vec4(c, 1.0);
  outShape = vec4(clamp(slope * 0.5 + 0.5, 0.0, 1.0), open, 1.0);
}`;

const albumFinish = (over) => compile(FULLSCREEN_VS, `#version 300 es
precision highp float;
in vec2 vUV;
uniform sampler2D uColor, uShape;
layout(location = 0) out vec4 outColor;
layout(location = 1) out vec4 outShape;
void main() {
  float first = ${Math.log2(over).toFixed(1)}, cover = textureLod(uColor, vUV, first).a;
  vec4 c = vec4(0.0), s = vec4(0.0);
  for (float l = first; l < 9.0 && c.a < 0.02; l += 1.0) { c = textureLod(uColor, vUV, l); s = textureLod(uShape, vUV, l); }
  float whole = max(c.a, 1e-3);
  outColor = vec4(c.rgb / whole, cover);
  outShape = s / whole;
}`, ["uColor", "uShape"]);
const [leafFinish, shotFinish] = [1, 2].map(albumFinish);

// Two arrays of pictures filled layer after layer by `paint(layer)`, which draws `over` times larger & leaves nothing where
// there is nothing. What lies around leaves takes the color of the nearest ones, or smaller versions would have dark fringes.
function album(w, h, count, finish, over, levels, wrap, paint) {
  const texture = (kind, inner, layers) => {
    const tex = gl.createTexture();
    gl.bindTexture(kind, tex);
    if (layers) gl.texStorage3D(kind, levels, inner, w, h, layers);
    else gl.texStorage2D(kind, 9, inner, w * over, h * over);
    gl.texParameteri(kind, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(kind, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(kind, gl.TEXTURE_WRAP_S, wrap);
    gl.texParameteri(kind, gl.TEXTURE_WRAP_T, wrap);
    return tex;
  };
  gl.activeTexture(gl.TEXTURE0);
  const formats = [gl.SRGB8_ALPHA8, gl.RGBA8];
  const rough = formats.map((f) => texture(gl.TEXTURE_2D, f)), fair = formats.map((f) => texture(gl.TEXTURE_2D_ARRAY, f, count));
  const depth = gl.createRenderbuffer();
  gl.bindRenderbuffer(gl.RENDERBUFFER, depth);
  gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_COMPONENT24, w * over, h * over);
  const [from, into] = [gl.createFramebuffer(), gl.createFramebuffer()], both = [gl.COLOR_ATTACHMENT0, gl.COLOR_ATTACHMENT1];
  gl.bindFramebuffer(gl.FRAMEBUFFER, from);
  rough.forEach((tex, i) => gl.framebufferTexture2D(gl.FRAMEBUFFER, both[i], gl.TEXTURE_2D, tex, 0));
  gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depth);
  gl.drawBuffers(both);
  gl.bindFramebuffer(gl.FRAMEBUFFER, into);
  const blank = gl.createVertexArray();
  gl.disable(gl.CULL_FACE);
  gl.clearColor(0, 0, 0, 0);
  for (let k = 0; k < count; k++) {
    gl.bindFramebuffer(gl.FRAMEBUFFER, from);
    gl.viewport(0, 0, w * over, h * over);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    paint(k);
    gl.disable(gl.BLEND);
    gl.disable(gl.DEPTH_TEST);
    gl.useProgram(finish.program);
    rough.forEach((tex, i) => {
      gl.activeTexture(gl.TEXTURE0 + i);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.generateMipmap(gl.TEXTURE_2D);
      gl.uniform1i(i ? finish.loc.uShape : finish.loc.uColor, i);
    });
    gl.bindFramebuffer(gl.FRAMEBUFFER, into);
    fair.forEach((tex, i) => gl.framebufferTextureLayer(gl.FRAMEBUFFER, both[i], tex, 0, k));
    gl.drawBuffers(both);
    gl.viewport(0, 0, w, h);
    gl.bindVertexArray(blank);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.activeTexture(gl.TEXTURE0);
  }
  for (const tex of fair) {
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, tex);
    gl.generateMipmap(gl.TEXTURE_2D_ARRAY);
    if (anisoExt && wrap === gl.REPEAT) gl.texParameterf(gl.TEXTURE_2D_ARRAY, anisoExt.TEXTURE_MAX_ANISOTROPY_EXT, Math.min(4, maxAniso));
  }
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  gl.bindVertexArray(null);
  for (const f of [from, into]) gl.deleteFramebuffer(f);
  for (const tex of rough) gl.deleteTexture(tex);
  gl.deleteRenderbuffer(depth);
  gl.deleteVertexArray(blank);
  gl.deleteProgram(finish.program);
  return { color: fair[0], shape: fair[1] };
}

const leafPainter = compile(...LEAF_PAINTER, ["uPx"]), barkPainters = BARKS.map((_, kind) => compile(FULLSCREEN_VS, BARK_PAINTER(kind), ["uOctaves"]));

// ---------------- Shaders ----------------
const OFFSET_MAX = 1.5; // farthest corner of a spray from its middle, in heights
// Whole models up to this many heights away, with all their sprays up to FULL heights
const NEAR_SIZES = 9;
const NEAR_M = 210;
const FULL_SIZES = QUALITY === 2 ? 1.25 : 0.9;
const STONE_SIZES = 45; // stones have few sides: whole, they cost no more than their picture
const GRASS_FULL_M = QUALITY === 2 ? 20 : 10;
const FEWER = 1.2;

const TREE_PLACE = `
layout(location = 4) in vec2 iUV;
layout(location = 5) in float iHeight;
layout(location = 6) in vec3 iShape; // size (log), turn, height of the trees around it (log)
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
uniform vec4 uCrown; // height of the middle of the crown, half-width, half-height, how dense it is
uniform vec3 uLeafTone; // mean color of the leaves
uniform float uTurns;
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
vec3 leafTone(float far) {
  vec3 tone = pow(iColor.rgb / 0.88, vec3(2.0)) * mix(vec3(0.84, 0.93, 1.03), vec3(1.14, 1.04, 0.86), chance(1.0));
  if (chance(3.0) < 0.02 * uTurns) tone *= mix(vec3(1.25, 1.05, 0.75), vec3(1.9, 1.15, 0.6), chance(5.0));
  return tone * mix(vec3(1.0), clamp(groundTone() / uLeafTone, 0.3, 2.2), 0.85 * far);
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
  nearEnd = min(size * uRange.x, uRange.y);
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

// Share of the light that gets through the crown, and between the trees around. "p" & "l" are counted in the axes of the plant.
const CROWN_SHADE = `
float throughCrown(vec4 crown, vec3 p, vec3 l) {
  if (crown.w <= 0.0) return 1.0;
  vec3 q = (p - vec3(0.0, crown.x, 0.0)) / crown.yzy, d = l / crown.yzy;
  float a = dot(d, d), b = dot(q, d), c = dot(q, q) - 1.0, det = b * b - a * c;
  if (det <= 0.0) return 1.0;
  float root = sqrt(det);
  return exp(-crown.w * (max(0.0, root - b) - max(0.0, -root - b)) / a);
}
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
  return vec2(left * (aPart.x < ${FIRST_BARK}.0 ? pow(keep, -0.40) : 1.0), keep);
}
`;

const PLACE_UNIFORMS = ["uViewProjRot", "uCenter", "uFromCam", "uFace", "uOrigin", "uStep", "uReliefScale", "uMetre", "uRange", "uCrown", "uLeafTone", "uTurns", "uGround", "uRocks", "uLightDir", "uLight", "uSteep", "uKeep", "uTime", "uSway", "uGloss", "uKinds", "uLeaves", "uLeafShape", "uMatColor", "uMatShape", "uMatMean", "uBall", "uShots", "uShotShape", "uLayer", "uLeafy"];
const HEAD = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2DArray;
${LIGHT_GLSL}`;

const LEAF_VS = `${HEAD}
${PLANT_VERTEX}
${TREE_PLACE}
${CROWN_SHADE}
uniform float uTime;
uniform float uSway;
out vec3 vColor;
out vec3 vNormal;
out vec3 vRel;
out vec2 vUV;
flat out float vLayer;
flat out vec3 vUp;
out float vFade;
out vec2 vLit; // shares of the sun & of the sky
flat out float vAround;
flat out float vVeil; // leaves closer than that to one another hide only a part of the sun
void main() {
  place();
  vec2 spray = sprayAt(dist / max(size, 1e-12));
  vec3 off = aOff * ${OFFSET_MAX.toFixed(1)};
  // Larger sprays are drawn back into the crown, which keeps its outline.
  vec3 p = aPos + off * (spray.x - 1.0) - aNormal.xyz * length(off) * 0.55 * max(spray.x - 1.0, 0.0);
  // The whole tree leans, limbs swing, leaves tremble.
  float gust = 0.6 + 0.4 * sin(uTime * 0.37 + iUV.x * 60.0), phase = iUV.x * 900.0 + iUV.y * 1300.0;
  float swing = aPart.x < ${FIRST_BARK}.0 ? 1.0 : 0.35;
  p.xz += uSway * gust * p.y * p.y * vec2(sin(uTime * 1.1 + phase), 0.6 * sin(uTime * 0.83 + phase * 1.7));
  p += uSway * gust * swing * dot(p.xz, p.xz) * vec3(0.0, 2.4 * sin(uTime * 2.1 + phase + p.x * 7.0 + p.z * 5.0), 0.0);
  p += uSway * gust * (aPart.x < ${FIRST_BARK}.0 ? 0.5 : 0.0) * off * sin(uTime * 6.0 + aPart.y * 1.7 + phase);
  p.xz *= broad;
  vec3 pos = foot + (east * p.x + north * p.z + up * p.y) * size;
  vNormal = east * aNormal.x + north * aNormal.z + up * aNormal.y;
  vec3 l = normalize(uLightDir), own = vec3(dot(l, east), dot(l, up), dot(l, north));
  vec2 woods = throughWoods(vec2(exp2((iShape.z - iShape.x) * 255.0 / 28.0), iColor.w), p.y, own.y);
  vLit = vShade * woods * vec2(throughCrown(uCrown, p, own), aNormal.w);
  vAround = vShade.x;
  vVeil = 0.06 * size;
  float tone = aPart.z / 255.0;
  vColor = aPart.x < ${FIRST_BARK}.0 ? leafTone(0.0) * mix(vec3(0.66, 0.70, 0.78), vec3(1.34, 1.28, 1.10), tone) : vec3(0.4 + 1.2 * tone);
  vLayer = aPart.x;
  vUV = aUV;
  vRel = pos;
  vUp = up;
  vFade = 1.0 - smoothstep(0.9 * nearEnd, nearEnd, dist); // once its picture is there
  gl_Position = uViewProjRot * vec4(pos, 1.0);
}`;
// From afar, leaves thinner than a pixel leave a haze of partly covered ones: their edge is only sharpened from close.
const LEAF_EDGE = `
float leafEdge(float cover, vec2 px, vec2 py) {
  float small = max(0.0, 0.5 * log2(max(dot(px, px), dot(py, py))));
  return clamp((cover - 0.5) / clamp(fwidth(cover), 0.02 + 0.13 * small, 1.0) + 0.5, 0.0, 1.0);
}`;
const leafProgram = compile(LEAF_VS, `${HEAD}
in vec3 vColor;
in vec3 vNormal;
in vec3 vRel;
in vec2 vUV;
flat in float vLayer;
flat in vec3 vUp;
in float vFade;
in vec2 vLit;
flat in float vAround;
flat in float vVeil;
uniform sampler2DArray uLeaves;
uniform sampler2DArray uLeafShape;
uniform vec3 uLightDir;
uniform float uMetre;
uniform float uGloss;
${SHADOW_GLSL}${AMBIENT_GLSL}
${TREE_LIGHT}
${LEAF_EDGE}
out vec4 outColor;
void main() {
  float fade = clamp(vFade * 1.25 - 0.25 * grain(gl_FragCoord.xy), 0.0, 1.0);
  if (fade < 0.05) discard;
  vec4 t = texture(uLeaves, vec3(vUV, vLayer));
  vec3 s = texture(uLeafShape, vec3(vUV, vLayer)).xyz, view = normalize(vRel), l = normalize(uLightDir);
  vec3 px = dFdx(vRel), py = dFdy(vRel), face = normalize(cross(normalize(px), normalize(py)));
  vec2 gx = dFdx(vUV), gy = dFdy(vUV);
  bool leafy = vLayer < ${FIRST_BARK}.0;
  float alpha = fade;
  if (leafy) {
    // Sprays seen from their edge, or right before the eye, fade out.
    alpha *= leafEdge(t.a, gx * ${LEAF_PX}.0, gy * ${LEAF_PX}.0) * smoothstep(0.03, 0.20, abs(dot(face, view))) * smoothstep(0.5, 1.6, length(vRel) / uMetre);
    if (alpha < 0.05) discard;
  }
  face *= -sign(dot(face, view));
  float turn = sign(gx.x * gy.y - gx.y * gy.x);
  vec3 side = normalize((px * gy.y - py * gx.y) * turn + 1e-14), rise = normalize((py * gx.x - px * gy.x) * turn + 1e-14);
  vec3 n = normalize(vNormal), bump = side * (s.x * 2.0 - 1.0) + rise * (s.y * 2.0 - 1.0);
  float sunlit = vLit.x, open = vLit.y * ambientOpen(vRel, vLit.y);
  // Where shadow maps tell what hides the sun, flecks of light get through: the crown only dims them a little.
  if (uNearSun.w > 0.0) sunlit = min(vAround, sunReaches(vRel, normalize(mix(face, n, 0.5)), leafy ? vVeil : 0.0)) * mix(1.0, sunlit / max(vAround, 1e-3), 0.3);
  vec3 color = t.rgb * vColor;
  if (leafy) {
    vec3 leaf = normalize(face + bump);
    outColor = vec4(litLeaves(color, normalize(n + leaf * 0.75), leaf, view, vUp, l, s.z, uGloss, sunlit, open, vAround), alpha);
  } else {
    n = normalize(n + bump * 0.9);
    outColor = vec4(litMatter(color, n, vUp, l, sunlit * mix(0.6, 1.0, s.z), open * s.z) + color * sunLight(vUp, l) * vec3(0.10, 0.12, 0.08) * vAround * open * s.z, alpha);
  }
}`, PLACE_UNIFORMS);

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

// ---------------- Pictures of the models, from all around & three heights ----------------
const SHOT_PX = QUALITY === 2 ? 144 : 96;
const SHOT_TURNS = 8;
const SHOT_TILTS = [6, 38, 74];
const PICTURED = GRASS; // grass & flowers are too small to be seen from afar

const shotPainter = compile(`${HEAD}
${PLANT_VERTEX}
uniform vec3 uRight, uTop, uToward;
uniform vec2 uBall; // height of the middle, radius
out vec3 vColor;
out vec4 vSide;
out vec2 vUV;
out float vDeep;
flat out float vLayer;
void main() {
  vec2 spray = sprayAt(4.0);
  vec3 off = aOff * ${OFFSET_MAX.toFixed(1)}, q = aPos + off * (spray.x - 1.0) - aNormal.xyz * length(off) * 0.55 * max(spray.x - 1.0, 0.0);
  vec3 p = (q - vec3(0.0, uBall.x, 0.0)) / uBall.y;
  float tone = aPart.z / 255.0;
  vColor = aPart.x < ${FIRST_BARK}.0 ? mix(vec3(0.66, 0.70, 0.78), vec3(1.34, 1.28, 1.10), tone) : vec3(0.4 + 1.2 * tone);
  vSide = aNormal;
  vUV = aUV;
  vLayer = aPart.x;
  vDeep = dot(p, uToward) * 0.5 + 0.5;
  gl_Position = vec4(dot(p, uRight), dot(p, uTop), -dot(p, uToward) * 0.9, 1.0);
}`, `${HEAD}
in vec3 vColor;
in vec4 vSide;
in vec2 vUV;
in float vDeep;
flat in float vLayer;
uniform sampler2DArray uLeaves;
layout(location = 0) out vec4 outColor;
layout(location = 1) out vec4 outShape;
void main() {
  vec4 t = vec4(0.5, 0.5, 0.5, 1.0);
  if (vLayer < ${NO_PICTURE}.0) {
    t = texture(uLeaves, vec3(vUV, vLayer));
    if (vLayer < ${FIRST_BARK}.0 && t.a < 0.42) discard;
    t.rgb *= vColor;
  }
  vec3 n = normalize(vSide.xyz);
  n /= abs(n.x) + abs(n.y) + abs(n.z);
  if (n.y < 0.0) n.xz = (1.0 - abs(n.zx)) * vec2(n.x < 0.0 ? -1.0 : 1.0, n.z < 0.0 ? -1.0 : 1.0);
  outColor = vec4(min(t.rgb, 1.0), 1.0);
  outShape = vec4(n.xz * 0.5 + 0.5, vSide.w, vDeep);
}`, ["uRight", "uTop", "uToward", "uBall", "uLeaves", "uKeep"]);

const shotProgram = compile(`${HEAD}
layout(location = 0) in vec2 aCorner;
${TREE_PLACE}
uniform vec2 uBall;
uniform float uLeafy;
out vec2 vCorner;
out vec3 vRel;
flat out float vReach;
flat out float vApart;
flat out vec3 vColor;
flat out vec4 vTurns; // cosine & sine of the turn of the two closest pictures
flat out vec4 vFrames; // column of both, row, share of the second
flat out vec2 vTilt; // sine & cosine
flat out vec3 vSun, vView; // in the axes of the plant
flat out vec2 vWoods;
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
  float turn = atan(own.z, own.x) / 6.2831853 * ${SHOT_TURNS}.0, first = floor(turn);
  float tilt = degrees(asin(clamp(own.y, -1.0, 1.0))) + 12.0 * (chance(9.0) - 0.5);
  float row = tilt < 22.0 ? 0.0 : tilt < 56.0 ? 1.0 : 2.0;
  vFrames = vec4(mod(first, ${SHOT_TURNS}.0), mod(first + 1.0, ${SHOT_TURNS}.0), row, smoothstep(0.25, 0.75, turn - first));
  vec2 a = vec2(first, first + 1.0) * 6.2831853 / ${SHOT_TURNS}.0;
  vTurns = vec4(cos(a.x), sin(a.x), cos(a.y), sin(a.y));
  float e = radians(row < 0.5 ? ${SHOT_TILTS[0]}.0 : row < 1.5 ? ${SHOT_TILTS[1]}.0 : ${SHOT_TILTS[2]}.0);
  vTilt = vec2(sin(e), cos(e));
  vec3 l = normalize(uLightDir);
  vSun = vec3(dot(l, east), dot(l, up), dot(l, north));
  vView = -own;
  vWoods = vec2(exp2((iShape.z - iShape.x) * 255.0 / 28.0), iColor.w);
  vCorner = aCorner;
  vRel = pos;
  vReach = uBall.y * size;
  vApart = smoothstep(500.0, 1800.0, dist / uMetre);
  vColor = uLeafy > 0.5 ? leafTone(smoothstep(0.12, 0.65, dist / uRange.z)) : stoneTone() * 2.0;
  gl_Position = uViewProjRot * vec4(pos, 1.0);
}`, `${HEAD}
in vec2 vCorner;
in vec3 vRel;
flat in float vReach;
flat in float vApart;
flat in vec3 vColor;
flat in vec4 vTurns, vFrames;
flat in vec2 vTilt;
flat in vec3 vSun, vView;
flat in vec2 vWoods;
flat in float vFade;
flat in vec2 vShade;
uniform vec3 uLightDir;
uniform sampler2DArray uShots;
uniform sampler2DArray uShotShape;
uniform float uLayer;
uniform float uLeafy;
uniform float uGloss;
uniform vec2 uBall;
uniform vec4 uCrown;
${CROWN_SHADE}
${SHADOW_GLSL}${AMBIENT_GLSL}
${TREE_LIGHT}
${LEAF_EDGE}
out vec4 outColor;
void main() {
  float fade = clamp(vFade * 1.25 - 0.25 * grain(gl_FragCoord.xy), 0.0, 1.0);
  if (fade < 0.05) discard;
  vec2 grid = vec2(${SHOT_TURNS}.0, ${SHOT_TILTS.length}.0), inside = clamp(vCorner * 0.5 + 0.5, 0.01, 0.99);
  vec2 dx = dFdx(vCorner) * 0.5 / grid, dy = dFdy(vCorner) * 0.5 / grid;
  vec3 one = vec3((vec2(vFrames.x, vFrames.z) + inside) / grid, uLayer), two = vec3((vec2(vFrames.y, vFrames.z) + inside) / grid, uLayer);
  float share = vFrames.w;
  vec4 t = share < 1.0 ? textureGrad(uShots, one, dx, dy) : vec4(0.0);
  if (share > 0.0) t = mix(t, textureGrad(uShots, two, dx, dy), share);
  vec2 res = grid * ${SHOT_PX}.0;
  float alpha = fade * leafEdge(t.a, dx * res, dy * res);
  if (alpha < 0.05) discard;
  vec4 s = share < 1.0 ? textureGrad(uShotShape, one, dx, dy) : vec4(0.0);
  if (share > 0.0) s = mix(s, textureGrad(uShotShape, two, dx, dy), share);
  // Side & place of what is seen, in the axes of the plant
  vec3 n = vec3(s.x * 2.0 - 1.0, 0.0, s.y * 2.0 - 1.0);
  n.y = 1.0 - abs(n.x) - abs(n.z);
  if (n.y < 0.0) n.xz = (1.0 - abs(n.zx)) * vec2(n.x < 0.0 ? -1.0 : 1.0, n.z < 0.0 ? -1.0 : 1.0);
  n = normalize(n);
  vec2 turn = normalize(mix(vTurns.xy, vTurns.zw, share));
  vec3 toward = vec3(turn.x * vTilt.y, vTilt.x, turn.y * vTilt.y), right = vec3(turn.y, 0.0, -turn.x), top = cross(toward, right);
  vec3 p = vec3(0.0, uBall.x, 0.0) + uBall.y * (right * vCorner.x + top * vCorner.y + toward * (s.w * 2.0 - 1.0));
  vec2 woods = throughWoods(vWoods, p.y, vSun.y);
  // The crown bulges out of its picture. From afar the maps are too coarse for a tree, which would hide the sun from itself.
  vec3 toSun = normalize(uLightDir);
  float hidden = vApart >= 1.0 ? 1.0 : mix(sunReaches(vRel + (toSun * 0.4 - normalize(vRel) * (s.w * 2.0 - 1.0)) * vReach, toSun, 0.9 * vReach), 1.0, vApart);
  float sunlit = min(vShade.x * woods.x * throughCrown(uCrown, p, vSun), hidden), open = vShade.y * s.z * (uLeafy > 0.5 ? woods.y : 1.0);
  open *= ambientOpen(vRel, open);
  vec3 color = t.rgb * vColor, up = vec3(0.0, 1.0, 0.0);
  if (uLeafy > 0.5) {
    float thin = 0.8 * smoothstep(0.0, 0.15, (t.g - t.r) / max(t.g, 0.001) + 0.10);
    outColor = vec4(litLeaves(color, n, n, vView, up, vSun, thin, 0.6 * uGloss, sunlit, open, vShade.x), alpha);
  } else {
    outColor = vec4(litMatter(color, n, up, vSun, min(vShade.x, hidden), open), alpha);
  }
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
const plantPrograms = [leafProgram, stoneProgram, grassProgram, shotProgram].map((p) => p.program);

// Shadow maps: the same outlines, without colors
const leafCaster = compile(LEAF_VS, `${HEAD}
in vec2 vUV;
flat in float vLayer;
uniform sampler2DArray uLeaves;
${LEAF_EDGE}
void main() {
  if (vLayer < ${FIRST_BARK}.0 && leafEdge(texture(uLeaves, vec3(vUV, vLayer)).a, dFdx(vUV) * ${LEAF_PX}.0, dFdy(vUV) * ${LEAF_PX}.0) < 0.5) discard;
}`, PLACE_UNIFORMS);
const stoneCaster = compile(STONE_VS, `${HEAD}
void main() {}`, PLACE_UNIFORMS);
// The picture of a plant as the sun sees it, a little behind its middle: the lit side of a crown stays lit.
const shotCaster = compile(`${HEAD}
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
  vFrame = vec2(mod(floor(atan(own.z, own.x) / 6.2831853 * ${SHOT_TURNS}.0 + 0.5), ${SHOT_TURNS}.0), tilt < 22.0 ? 0.0 : tilt < 56.0 ? 1.0 : 2.0);
  vCorner = aCorner;
  gl_Position = uViewProjRot * vec4(pos, 1.0);
}`, `${HEAD}
in vec2 vCorner;
flat in vec2 vFrame;
uniform sampler2DArray uShots;
uniform float uLayer;
void main() {
  vec2 grid = vec2(${SHOT_TURNS}.0, ${SHOT_TILTS.length}.0), inside = clamp(vCorner * 0.5 + 0.5, 0.01, 0.99);
  if (textureGrad(uShots, vec3((vFrame + inside) / grid, uLayer), dFdx(vCorner) * 0.5 / grid, dFdy(vCorner) * 0.5 / grid).a < 0.4) discard;
}`, PLACE_UNIFORMS);

// ---------------- Models: 1 unit high, before the stretch ----------------
const VERTEX = 36; // bytes: place (3 f32), normal & light seen (4 i8), picture (2 f32), layer, rank, tone (4 u8), way to the middle (4 i16)
const smoothCourse = (points, steps) => {
  // Through the points, without a corner
  const out = [], at = (i) => points[Math.max(0, Math.min(points.length - 1, i))];
  for (let i = 0; i + 1 < points.length; i++) {
    for (let s = 0; s < steps; s++) {
      const t = s / steps, [a, b, c, d] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
      out.push([0, 1, 2, 3].map((k) => 0.5 * (2 * b[k] + (c[k] - a[k]) * t + (2 * a[k] - 5 * b[k] + 4 * c[k] - d[k]) * t * t + (3 * b[k] - a[k] - 3 * c[k] + d[k]) * t ** 3)));
    }
  }
  return [...out, points[points.length - 1]];
};

class Plant {
  constructor(seed) {
    this.parts = [];
    this.rnd = randomFrom(seed + 3);
    // The crown is a cloud of leaves in an egg: height of its middle, half-width, half-height, and how dense it is.
    this.crown = [0.6, 0.3, 0.3, 0];
    this.leaf = "bush";
    this.gloss = 0.35;
    this.turns = 0; // how readily its leaves turn yellow before the others
    this.least = 0.45; // share of its sprays that is left when it is replaced by its picture
  }
  // Something drawn as long as the plant is close enough for its rank, from 0 (always) to 1 (at one's feet only)
  part(rank) {
    const part = { rank, v: [], i: [] };
    this.parts.push(part);
    return part;
  }
  // Share of the sky seen from inside the crown
  openness(p) {
    const [y, w, h, thick] = this.crown;
    if (!thick) return 1;
    const q = [p[0] / w, (p[1] - y) / h, p[2] / w];
    let sum = 0;
    for (const [x, up, z, share] of [[0, 1, 0, 0.3], [0.75, 0.66, 0, 0.175], [-0.75, 0.66, 0, 0.175], [0, 0.66, 0.75, 0.175], [0, 0.66, -0.75, 0.175]]) {
      const d = [x / w, up / h, z / w], a = v3Dot(d, d), b = v3Dot(q, d), c = v3Dot(q, q) - 1, det = b * b - a * c;
      sum += share * (det <= 0 ? 1 : Math.exp(-thick * (Math.max(0, (Math.sqrt(det) - b) / a) - Math.max(0, (-Math.sqrt(det) - b) / a))));
    }
    return sum;
  }
  vertex(part, p, n, u, v, layer, { off = [0, 0, 0], tone = 0.5, open = 1 } = {}) {
    part.v.push([p, n, u, v, layer, off, tone, open]);
    return part.v.length - 1;
  }
  // A limb through `points` ([x, y, z, radius]). The bark is `grain` times smaller than the plant.
  tube(points, sides, bark, { rank = 0, tone = 0.5, grain = 11, flare = 0 } = {}) {
    const part = this.part(rank), layer = layerOf[bark];
    const turns = Math.max(1, Math.round(6.28 * points[0][3] * grain * 0.8));
    let side = null, along = 0;
    points.forEach((p, i) => {
      const a = points[Math.max(0, i - 1)], b = points[Math.min(points.length - 1, i + 1)], axis = v3Norm(v3Sub(b, a));
      // Carried along from ring to ring: the limb is never twisted.
      side ||= Math.abs(axis[0]) > 0.8 ? [0, 0, 1] : [1, 0, 0];
      side = v3Norm(v3Sub(side, v3Scale(axis, v3Dot(side, axis))));
      const other = v3Cross(side, axis);
      if (i) along += Math.hypot(...v3Sub(p, points[i - 1]).slice(0, 3));
      for (let k = 0; k <= sides; k++) {
        const t = (k / sides) * 2 * Math.PI, n = v3Add(v3Scale(side, Math.cos(t)), v3Scale(other, Math.sin(t)));
        // The foot of a trunk spreads into roots.
        const root = flare * 0.7 * Math.exp(-Math.max(0, p[1]) * 34) * (0.55 + 0.45 * Math.cos(5 * t + 1) + 0.25 * Math.cos(3 * t));
        const off = v3Scale(n, p[3] * (1 + root));
        this.vertex(part, v3Add(p, off), v3Norm(v3Add(n, [0, root * 0.4, 0])), (k / sides) * turns, along * grain, layer, { off: rank ? off : [0, 0, 0], tone });
        if (i && k) { const q = part.v.length - 1, r = sides + 1; part.i.push(q - 1 - r, q - r, q - 1, q - r, q, q - 1); }
      }
    });
    return this;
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
  // A cloud of sprays around `center`, at the end of twigs that part from there
  clump(center, radii, twigs, sprays, size, leaf, heart, { flat = 0, hang = 0, bark = "barkRough" } = {}) {
    const { rnd } = this, away = v3Norm(v3Add(v3Sub(center, heart), [0, 0.02, 0]));
    for (let i = 0; i < twigs; i++) {
      const y = 1 - (2 * (i + 0.5)) / twigs, a = i * 2.39996 + rnd(), r = Math.sqrt(1 - y * y);
      const out = v3Norm(v3Add([Math.cos(a) * r, y * (1 - flat), Math.sin(a) * r], v3Scale(away, 0.55)));
      const reach = 0.62 + 0.38 * rnd(), tip = [0, 1, 2].map((k) => center[k] + out[k] * radii[k % 2] * reach);
      const knee = [0, 1, 2].map((k) => center[k] + out[k] * radii[k % 2] * reach * 0.5 + (k === 1 ? -0.004 : 0));
      this.tube([[...center, 0.0032], [...knee, 0.0022], [...tip, 0.0009]], 4, bark, { rank: 0.3 + 0.6 * rnd() });
      for (let j = 0; j < sprays; j++) {
        const t = 0.25 + 0.75 * ((j + 0.5) / sprays), wild = this.direction();
        const root = [0, 1, 2].map((k) => mix(center[k], tip[k], t) + wild[k] * size * 0.12);
        let up = v3Norm(v3Add(v3Add(v3Scale(out, 0.75), v3Scale(this.direction(), 0.75)), [0, 0.12 - hang * 2.2, 0]));
        if (flat) up = v3Norm([up[0], up[1] * (1 - flat) + 0.10, up[2]]);
        // Leaves face the light: outwards & upwards.
        const face = v3Norm(v3Add(v3Add(v3Scale(out, 0.5), [0, 0.65, 0]), v3Scale(this.direction(), 0.75)));
        const right = v3Norm(v3Cross(up, face)), s = size * (0.75 + 0.5 * rnd());
        const base = v3Sub(root, v3Scale(up, s * 0.35));
        const normalAt = (p) => v3Norm(v3Add(v3Add(v3Scale(v3Norm([0, 1, 2].map((k) => (p[k] - center[k]) / radii[k % 2])), 0.9), v3Scale(v3Norm(v3Sub(p, heart)), 0.75)), [0, 0.35, 0]));
        const openAt = (p) => {
          const d = [0, 1, 2].map((k) => (p[k] - center[k]) / radii[k % 2]);
          return mix(0.62, 1, clamp01(Math.hypot(...d) * 0.8)) * mix(0.80, 1, clamp01(0.6 + 0.5 * d[1]));
        };
        this.card(base, up, right, s, s, leaf, { rank: rnd(), normalAt, openAt, tone: clamp01(0.32 + 0.36 * rnd() + 0.2 * (t - 0.5)) });
      }
    }
  }
  // Trunk with limbs carrying clumps inside a crown. Everything is in shares of the height.
  broadleaf({ leaf, bark = "barkRough", tone = 0.5, trunk = 0.026, clear = 0.28, crown = [0.36, 0.38], middle = 0.62, clumps = 16, twigs = 5, sprays = 5, size = 0.115, flat = 0, hang = 0, lean = 0.02, top = 0.85, clump = 0.42, cap = 0, thick = 1.5, flare = 0.9 }) {
    const { rnd } = this;
    trunk *= 0.68;
    this.leaf = leaf;
    this.crown = [middle, crown[0], crown[1], thick / Math.min(...crown)];
    const bend = [(rnd() - 0.5) * lean * 2, (rnd() - 0.5) * lean * 2];
    const stem = (t) => [Math.sin(t * 2.6) * bend[0] * 4, t, Math.sin(t * 2.1 + 1) * bend[1] * 4 - Math.sin(1) * bend[1] * 4];
    const fork = middle * top, end = middle + crown[1] * 0.45;
    const girth = (t) => trunk * (t < clear ? mix(1.12, 0.92, t / clear) : mix(0.92, 0.12, ((t - clear) / (end - clear)) ** 0.8));
    this.tube([-0.03, 0, 0.012, 0.03, 0.055, 0.10, ...Array.from({ length: 7 }, (_, k) => mix(0.18, end, k / 6))].map((t) => [...stem(t), girth(Math.max(0, t))]), 12, bark, { tone, flare });
    const heart = stem(middle);
    for (let i = 0; i < clumps; i++) {
      // Spread evenly around the crown; a cap keeps to its top.
      const y = cap ? 1 - cap * ((i + 0.5) / clumps) : 1 - ((2 * (i + 0.6)) / (clumps + 0.4)) * 0.92;
      const a = i * 2.39996 + rnd() * 0.6, r = Math.sqrt(Math.max(0, 1 - y * y)) || 0.05;
      const k = 0.44 + 0.44 * rnd() * (0.7 + 0.3 * Math.sin(3 * a + 5 * y)), large = clump * (0.66 + 0.50 * rnd());
      const at = [heart[0] + Math.cos(a) * r * crown[0] * k, middle + y * crown[1] * k, heart[2] + Math.sin(a) * r * crown[0] * k];
      const low = Math.max(clear * (0.9 + 0.2 * rnd()), Math.min(fork, at[1] - 0.08 - 0.40 * r * crown[0] - 0.08 * rnd()));
      const from = stem(low), thickness = Math.min(girth(low) * 0.62, trunk * (0.30 + 0.25 * r));
      const wild = () => (rnd() - 0.5) * 0.05;
      const course = smoothCourse([[...from, thickness], [mix(from[0], at[0], 0.32) + wild(), mix(from[1], at[1], 0.30), mix(from[2], at[2], 0.32) + wild(), thickness * 0.72], [mix(from[0], at[0], 0.7) + wild(), mix(from[1], at[1], 0.62), mix(from[2], at[2], 0.7) + wild(), thickness * 0.45], [...at, thickness * 0.16]], 2);
      this.tube(course, 6, bark, { tone, rank: i % 3 ? 0.20 + 0.3 * (i / clumps) : 0 });
      this.clump(at, [crown[0] * large * 1.1, crown[1] * large], twigs, sprays, size, leaf, heart, { flat, hang, bark });
    }
    return this;
  }
  // Whorls of boughs around a straight stem, shorter towards the top.
  conifer({ leaf = "spruce", bark = "barkRough", tone = 0.5, trunk = 0.014, clear = 0.07, width = 0.19, whorls = 26, boughs = 7, droop = 0.35, power = 0.85, ragged = 0.2, hang = 0.5 }) {
    const { rnd } = this;
    this.leaf = leaf;
    this.gloss = 0.25;
    this.least = 0.45;
    const middle = mix(clear, 1, 0.40);
    this.crown = [middle, width * 0.85, (1 - clear) * 0.58, 0.8 / width];
    this.tube([-0.03, 0, 0.02, 0.06, 0.3, 0.6, 0.985].map((y) => [0, y, 0, trunk * mix(1, 0.06, Math.max(0, y) ** 0.9)]), 9, bark, { tone, flare: 0.6 });
    for (let i = 0; i < whorls; i++) {
      const t = i / (whorls - 1), y = mix(clear, 0.965, t ** 0.92);
      const len = width * (1 - t) ** power * (0.88 + 0.24 * rnd()) + 0.02, turn = i * 1.13;
      const n = Math.max(4, Math.round(boughs * (1 - 0.35 * t)));
      for (let b = 0; b < n; b++) {
        const a = turn + ((b + 0.5 * (rnd() - 0.5)) / n) * 6.2832, out = [Math.cos(a), 0, Math.sin(a)];
        const l = len * (1 + ragged * (rnd() - 0.5) * 2), fall = droop * (1 - 0.8 * t) - 0.75 * t * t + 0.15 * (rnd() - 0.5);
        const up = v3Norm([out[0], -fall + 0.1, out[2]]), across = v3Norm(v3Add(v3Cross(up, [0, 1, 0]), [0, 0.35 * (rnd() - 0.5), 0]));
        const root = [0, y + 0.02 * (rnd() - 0.5), 0], tone1 = 0.35 + 0.3 * rnd();
        const normalAt = (p) => v3Norm([p[0] / (len + 0.02) + out[0] * 0.25, 0.55 + 0.4 * t, p[2] / (len + 0.02) + out[2] * 0.25]);
        const openAt = (p) => mix(0.22, 1, clamp01(Math.hypot(p[0], p[2]) / (len + 0.01)) ** 0.8) * mix(0.75, 1, t);
        // A bough lies flat, and small ones hang below it.
        this.card(root, up, across, l * 0.80, l * 1.08, leaf, { rank: 0.5 * rnd(), normalAt, openAt, tone: tone1, bends: 2, sag: -0.35 });
        for (let j = 0; j < 2; j++) {
          const s = 0.42 + 0.34 * j, from = v3Add(root, v3Scale(up, l * s)), side = v3Scale(across, (j ? 1 : -1) * 0.35);
          this.card(from, v3Norm([out[0] * 0.45 + side[0], -hang + 0.15 * rnd(), out[2] * 0.45 + side[2]]), v3Norm(v3Add(up, v3Scale(side, 0.8))), l * 0.46, l * (0.50 - 0.16 * j), leaf, { rank: 0.45 + 0.55 * rnd(), normalAt, openAt: (p) => 0.75 * openAt(p), tone: tone1 - 0.08 });
        }
      }
    }
    for (const a of [0, 1.05, 2.1]) this.card([0, 0.9, 0], [0, 1, 0], [Math.cos(a), 0, Math.sin(a)], 0.05, 0.1, leaf, { normalAt: (p) => v3Norm([p[0], 0.05, p[2]]) });
    return this;
  }
  palm({ leaf = "palm", bark = "barkPalm", tone = 0.5, trunk = 0.018, stem = 0.82, fronds = 26, length = 0.34, width = 0.20, lean = 0.10, sag = 1.5 }) {
    const { rnd } = this;
    this.leaf = leaf;
    this.gloss = 0.8;
    this.least = 0.7;
    const at = (t) => [lean * t * t, t * stem, lean * 0.4 * Math.sin(t * 2)];
    this.tube([0, 0.03, 0.08, 0.25, 0.45, 0.65, 0.85, 1].map((t) => [...at(t), trunk * (1.15 - 0.35 * t)]), 10, bark, { tone, grain: 7, flare: 0.5 });
    const head = at(1);
    this.crown = [head[1] + 0.02, length * 0.8, length * 0.55, 1.0 / length];
    for (let i = 0; i < fronds; i++) {
      const a = i * 2.39996, k = i / fronds, up = v3Norm([Math.cos(a), mix(1.7, -0.55, k), Math.sin(a)]);
      const right = v3Norm(v3Add(v3Cross(up, [0, 1, 0.001]), [0, 0.5 * (rnd() - 0.5), 0]));
      const openAt = (p) => mix(0.35, 1, clamp01(Math.hypot(...v3Sub(p, head)) / (length * 0.6))) * mix(1, 0.6, k);
      this.card(head, up, right, width, length * (0.88 + 0.24 * rnd()), leaf, { rank: rnd() * 0.8, normalAt: (p) => v3Norm(v3Add(v3Sub(p, head), [0, length * 0.7, 0])), openAt, tone: 0.65 - 0.35 * k, bends: 5, sag });
    }
    return this;
  }
  // Rosette of fronds that rise from the ground
  fronds(leaf, count, { width, length, rise = 1.5, sag = 1.5 }) {
    for (let i = 0; i < count; i++) {
      const a = i * 2.39996, up = v3Norm([Math.cos(a), rise - 0.9 * (i / count), Math.sin(a)]);
      this.card([0, 0, 0], up, v3Norm(v3Cross(up, [0, 1, 0])), width, length * (0.8 + 0.3 * this.rnd()), leaf, { rank: this.rnd() * 0.9, normalAt: (q) => v3Norm([q[0], 0.8, q[2]]), openAt: (q) => mix(0.3, 1, clamp01(Math.hypot(...q) * 1.4)), tone: 0.3 + 0.4 * this.rnd(), bends: 4, sag });
    }
    this.leaf = leaf;
    return this;
  }
  bush({ leaf, spread = 0.75, clumps = 6, twigs = 5, sprays = 8, size = 0.36 }) {
    const { rnd } = this, heart = [0, 0.25, 0];
    this.leaf = leaf;
    this.crown = [0.40, spread, 0.55, 1.3 / 0.55];
    for (let i = 0; i < clumps; i++) {
      const a = i * 2.4 + rnd(), r = i ? spread * (0.38 + 0.25 * rnd()) : 0, at = [Math.cos(a) * r, 0.34 + 0.26 * rnd() - 0.15 * r, Math.sin(a) * r];
      this.tube([[at[0] * 0.1, -0.05, at[2] * 0.1, 0.022], [at[0] * 0.55, at[1] * 0.45, at[2] * 0.55, 0.016], [...at, 0.007]], 5, "barkSmooth", { rank: 0.2, grain: 3 });
      this.clump(at, [spread * 0.48, 0.34], twigs, sprays, size, leaf, heart, { bark: "barkSmooth" });
    }
    return this;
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

function buttresses(p, count, reach, height) {
  for (let i = 0; i < count; i++) {
    const a = (i / count) * 6.2832 + 0.3, [x, z] = [Math.cos(a), Math.sin(a)];
    p.tube([[x * reach, -0.02, z * reach, 0.004], [x * reach * 0.5, height * 0.22, z * reach * 0.5, 0.0065], [x * reach * 0.2, height * 0.62, z * reach * 0.2, 0.007], [x * 0.006, height, z * 0.006, 0.004]], 6, "barkSmooth");
    p.tube([[x * reach * 0.6, -0.02, z * reach * 0.6, 0.008], [x * reach * 0.28, height * 0.2, z * reach * 0.28, 0.010], [x * 0.01, height * 0.6, z * 0.01, 0.008]], 6, "barkSmooth");
  }
  return p;
}

const waxy = (p, gloss) => { p.gloss = gloss; return p; };
const turning = (p, turns) => { p.turns = turns; return p; };

// Same order as `Kind` in flora.rs. Stones come at several levels of detail.
const MODELS = [
  (p) => p.conifer({}), // Spruce
  (p) => p.broadleaf({ leaf: "pine", tone: 0.68, trunk: 0.018, clear: 0.5, crown: [0.21, 0.27], middle: 0.74, clumps: 14, sprays: 5, size: 0.105, clump: 0.38, flat: 0.4, lean: 0.03, thick: 1.1 }), // Scots pine
  (p) => turning(p.conifer({ leaf: "larch", width: 0.2, whorls: 22, boughs: 6, droop: 0.15, power: 0.8, clear: 0.14, ragged: 0.35, hang: 0.8 }), 0.7), // Larch
  (p) => p.conifer({ trunk: 0.014, clear: 0.16, width: 0.135, whorls: 30, boughs: 7, droop: 0.2, power: 0.65, ragged: 0.28, hang: 0.25 }), // Fir
  (p) => p.conifer({ tone: 0.75, trunk: 0.026, clear: 0.34, width: 0.11, whorls: 30, boughs: 7, droop: 0.3, power: 0.45, ragged: 0.4 }), // Redwood
  (p) => { // Cypress
    p.leaf = "cypress";
    p.least = 0.4;
    p.crown = [0.50, 0.085, 0.47, 14];
    p.tube([[0, -0.03, 0, 0.016], [0, 0.4, 0, 0.010], [0, 0.95, 0, 0.002]], 7, "barkSmooth");
    for (let i = 0; i < 260; i++) {
      const t = i / 260, a = i * 2.39996, r = 0.085 * Math.sin(Math.PI * Math.min(1, 0.09 + 0.88 * t ** 0.8)) ** 0.8, out = [Math.cos(a), 0, Math.sin(a)];
      p.card([out[0] * r * 0.45, 0.03 + 0.85 * t, out[2] * r * 0.45], v3Norm([out[0] * 0.4, 1, out[2] * 0.4]), v3Norm([-out[2] + 0.6 * (p.rnd() - 0.5), 0, out[0] + 0.6 * (p.rnd() - 0.5)]), 0.06, 0.105, "cypress", {
        rank: p.rnd(), tone: 0.3 + 0.4 * p.rnd(), normalAt: (q) => v3Norm([q[0] + out[0] * 0.02, 0.022, q[2] + out[2] * 0.02]), openAt: (q) => mix(0.35, 1, clamp01(Math.hypot(q[0], q[2]) / (r + 0.01))) });
    }
    return p;
  },
  (p) => p.broadleaf({ leaf: "pine", tone: 0.62, trunk: 0.024, clear: 0.58, crown: [0.42, 0.17], middle: 0.80, clumps: 20, sprays: 5, size: 0.11, cap: 1.0, flat: 0.55, clump: 0.36, top: 0.86, lean: 0.03, thick: 1.0 }), // Stone pine
  (p) => turning(p.broadleaf({ leaf: "oak", trunk: 0.034, clear: 0.22, crown: [0.45, 0.38], middle: 0.60, clumps: 19, twigs: 5, size: 0.125, top: 0.78, lean: 0.04 }), 0.4), // Oak
  (p) => turning(p.broadleaf({ leaf: "beech", bark: "barkSmooth", trunk: 0.026, clear: 0.30, crown: [0.34, 0.38], middle: 0.62, clumps: 18, twigs: 5, size: 0.115 }), 0.6), // Beech
  (p) => turning(p.broadleaf({ leaf: "maple", trunk: 0.026, clear: 0.24, crown: [0.36, 0.38], middle: 0.61, clumps: 17, twigs: 5, size: 0.12 }), 1.0), // Maple
  (p) => turning(p.broadleaf({ leaf: "birch", bark: "barkBirch", trunk: 0.014, clear: 0.28, crown: [0.21, 0.37], middle: 0.62, clumps: 17, size: 0.10, hang: 0.25, clump: 0.40, lean: 0.03, thick: 1.0, flare: 0.5 }), 1.0), // Birch
  (p) => turning(p.broadleaf({ leaf: "birch", bark: "barkSmooth", trunk: 0.017, clear: 0.12, crown: [0.115, 0.46], middle: 0.54, clumps: 22, size: 0.085, clump: 0.40, lean: 0.01 }), 0.8), // Poplar
  (p) => { // Weeping willow
    p.broadleaf({ leaf: "willow", trunk: 0.04, clear: 0.26, crown: [0.42, 0.24], middle: 0.70, clumps: 13, twigs: 4, sprays: 5, size: 0.15, cap: 1.1, top: 0.8, hang: 0.35 });
    for (let i = 0; i < 230; i++) {
      const a = i * 2.39996, r = 0.44 * Math.sqrt((i + 12) / 242), h = 0.72 + 0.23 * Math.sqrt(1 - Math.min(1, (r / 0.46) ** 2));
      const l = Math.min(h - 0.06, (0.30 + 0.30 * p.rnd()) * (0.5 + 0.6 * r / 0.44)), out = [Math.cos(a), 0, Math.sin(a)];
      p.card([out[0] * r, h, out[2] * r], v3Norm([out[0] * 0.10, -1, out[2] * 0.10]), v3Norm([-out[2] + 1.2 * (p.rnd() - 0.5), 0, out[0] + 1.2 * (p.rnd() - 0.5)]), 0.13, l, "willow", {
        rank: p.rnd(), tone: 0.35 + 0.4 * p.rnd(), normalAt: () => v3Norm([out[0], 0.4, out[2]]), openAt: (q) => mix(0.3, 1, clamp01(r / 0.40)) * mix(0.75, 1, clamp01(q[1])) });
    }
    p.crown = [0.58, 0.46, 0.40, 2.6];
    return p;
  },
  (p) => waxy(p.broadleaf({ leaf: "olive", trunk: 0.055, clear: 0.22, crown: [0.50, 0.34], middle: 0.62, clumps: 15, size: 0.165, lean: 0.07, top: 0.7, thick: 1.1, flare: 1.3 }), 0.6), // Olive
  (p) => waxy(p.broadleaf({ leaf: "laurel", trunk: 0.038, clear: 0.24, crown: [0.50, 0.33], middle: 0.64, clumps: 18, twigs: 5, size: 0.135, lean: 0.04, thick: 1.8 }), 0.8), // Holm oak
  (p) => waxy(p.broadleaf({ leaf: "laurel", bark: "barkSmooth", trunk: 0.026, clear: 0.22, crown: [0.33, 0.40], middle: 0.59, clumps: 18, size: 0.125 }), 1.0), // Magnolia & laurels
  (p) => p.broadleaf({ leaf: "acacia", trunk: 0.028, clear: 0.42, crown: [0.62, 0.12], middle: 0.85, clumps: 26, twigs: 5, sprays: 5, size: 0.16, cap: 0.9, flat: 0.72, clump: 0.30, top: 0.62, lean: 0.06, thick: 0.9 }), // Umbrella thorn
  (p) => { // Baobab
    p.leaf = "teak";
    p.crown = [0.80, 0.42, 0.18, 4];
    p.tube(smoothCourse([[0, -0.04, 0, 0.15], [0, 0.06, 0, 0.14], [0, 0.3, 0, 0.135], [0, 0.5, 0, 0.112], [0, 0.6, 0, 0.06], [0, 0.63, 0, 0.002]], 2), 18, "barkSmooth", { tone: 0.6, grain: 5, flare: 0.25 });
    for (let i = 0; i < 15; i++) {
      const a = i * 2.39996, r = 0.2 + 0.2 * p.rnd(), y = 0.8 + 0.13 * p.rnd(), at = [Math.cos(a) * r, y, Math.sin(a) * r];
      p.tube(smoothCourse([[Math.cos(a) * 0.05, 0.50, Math.sin(a) * 0.05, 0.045], [at[0] * 0.62, 0.68, at[2] * 0.62, 0.022], [...at, 0.005]], 3), 7, "barkSmooth", { tone: 0.6, grain: 5 });
      p.clump(at, [0.12, 0.08], 5, 5, 0.10, "teak", [0, 0.74, 0], { flat: 0.3 });
    }
    return p;
  },
  (p) => p.broadleaf({ leaf: "teak", bark: "barkSmooth", trunk: 0.020, clear: 0.42, crown: [0.29, 0.30], middle: 0.70, clumps: 15, size: 0.125 }), // Teak
  (p) => buttresses(p.broadleaf({ leaf: "beech", bark: "barkSmooth", tone: 0.62, trunk: 0.022, clear: 0.66, crown: [0.34, 0.15], middle: 0.85, clumps: 22, size: 0.085, cap: 1.15, flat: 0.45, top: 0.86, clump: 0.34, lean: 0.005 }), 6, 0.10, 0.15), // Kapok, above all others
  (p) => waxy(buttresses(p.broadleaf({ leaf: "laurel", bark: "barkSmooth", trunk: 0.017, clear: 0.55, crown: [0.25, 0.20], middle: 0.79, clumps: 18, size: 0.085, lean: 0.012, top: 0.88 }), 4, 0.065, 0.09), 0.8), // Dipterocarp
  (p) => { // Strangler fig, with hanging roots
    p.broadleaf({ leaf: "laurel", bark: "barkSmooth", trunk: 0.045, clear: 0.24, crown: [0.54, 0.34], middle: 0.64, clumps: 22, twigs: 5, size: 0.12, top: 0.74, flare: 1.4 });
    for (let i = 0; i < 22; i++) {
      const a = i * 2.39996, r = 0.05 + 0.27 * p.rnd() ** 1.6, w = 0.0008 + 0.0022 * p.rnd() ** 2, bow = 0.03 * (p.rnd() - 0.5);
      p.tube([[Math.cos(a) * r, -0.03, Math.sin(a) * r, w * 1.3], [Math.cos(a) * r * 0.96 + bow, 0.25, Math.sin(a) * r * 0.96, w], [Math.cos(a) * r * 0.86, 0.52, Math.sin(a) * r * 0.86, w * 0.8]], 5, "barkSmooth", { rank: 0.3 * p.rnd(), tone: 0.4 });
    }
    return waxy(p, 0.9);
  },
  (p) => p.palm({ lean: 0.2, stem: 0.84, length: 0.34, width: 0.21 }), // Coconut
  (p) => p.palm({ tone: 0.6, trunk: 0.028, lean: 0.03, stem: 0.78, fronds: 40, length: 0.33, width: 0.16, sag: 1.2 }), // Date palm
  (p) => { // Mangrove on its stilts
    p.broadleaf({ leaf: "laurel", trunk: 0.024, clear: 0.42, crown: [0.44, 0.29], middle: 0.69, clumps: 16, size: 0.14, top: 0.8, flare: 0 });
    for (let i = 0; i < 17; i++) {
      const a = i * 2.39996, r = 0.14 + 0.2 * p.rnd(), y = 0.28 * (0.65 + 0.5 * p.rnd());
      const arc = (t) => [Math.cos(a) * r * Math.sin((t * Math.PI) / 2), mix(y, -0.05, t * t), Math.sin(a) * r * Math.sin((t * Math.PI) / 2), 0.0085];
      p.tube([0, 0.2, 0.4, 0.6, 0.8, 1].map(arc), 6, "barkRough");
    }
    return waxy(p, 1.0);
  },
  (p) => p.palm({ leaf: "fern", tone: 0.35, trunk: 0.030, lean: 0.03, stem: 0.68, fronds: 22, length: 0.52, width: 0.30, sag: 1.5 }), // Tree fern
  (p) => { // Bamboo
    p.leaf = "bamboo";
    p.crown = [0.68, 0.30, 0.42, 4];
    for (let i = 0; i < 17; i++) {
      const a = i * 2.39996, r = 0.03 + 0.09 * Math.sqrt(p.rnd()), h = 0.72 + 0.27 * p.rnd(), o = 0.08 + 0.14 * p.rnd();
      const at = (t) => [Math.cos(a) * (r + o * t * t), h * t, Math.sin(a) * (r + o * t * t)];
      p.tube([[...at(0), 0.0075], [...at(0.4), 0.0065], [...at(0.75), 0.0045], [...at(1), 0.0012]], 6, "cactus", { tone: 0.95, grain: 0.1 });
      for (let k = 0; k < 13; k++) {
        const t = 0.32 + 0.68 * (k / 12), b = a + k * 2.4;
        p.card(at(t), v3Norm([Math.cos(b), 0.35, Math.sin(b)]), v3Norm([-Math.sin(b), 0.25, Math.cos(b)]), 0.14, 0.17, "bamboo", { rank: p.rnd(), tone: 0.3 + 0.4 * p.rnd(), normalAt: (q) => v3Norm([q[0], 0.2, q[2]]), openAt: (q) => mix(0.4, 1, clamp01(Math.hypot(q[0], q[2]) / 0.22)), bends: 2, sag: 0.9 });
      }
    }
    return p;
  },
  (p) => { // Saguaro
    p.leaf = "cactus";
    const skin = (points) => p.tube(points, 24, "cactus", { grain: 4 });
    const domed = (x, z, y0, y1, r) => [[x, y0, z, r * 0.9], [x, mix(y0, y1, 0.5), z, r], [x, y1 - r * 0.9, z, r * 0.95], [x, y1 - r * 0.3, z, r * 0.65], [x, y1, z, 0.001]];
    skin(domed(0, 0, -0.03, 1, 0.055));
    for (const [a, y, r, h] of [[0.4, 0.36, 0.17, 0.82], [3.3, 0.46, 0.16, 0.74], [1.9, 0.52, 0.15, 0.86]]) {
      const [c, s] = [Math.cos(a), Math.sin(a)];
      skin(smoothCourse([[0, y, 0, 0.030], [c * r * 0.7, y, s * r * 0.7, 0.032], [c * r, y + 0.07, s * r, 0.036], [c * r, mix(y, h, 0.6), s * r, 0.038], [c * r, h - 0.03, s * r, 0.032], [c * r, h, s * r, 0.001]], 2));
    }
    return p;
  },
  (p) => { // Joshua tree
    p.leaf = "yucca";
    p.crown = [0.76, 0.34, 0.26, 2];
    p.tube([[0, -0.03, 0, 0.05], [0, 0.03, 0, 0.045], [0.01, 0.25, 0, 0.042], [0.02, 0.42, 0.01, 0.036]], 10, "barkRough", { tone: 0.6, grain: 5, flare: 0.5 });
    for (let i = 0; i < 11; i++) {
      const a = i * 2.39996, r = 0.12 + 0.2 * p.rnd(), y = 0.62 + 0.28 * p.rnd(), at = [Math.cos(a) * r, y, Math.sin(a) * r];
      p.tube(smoothCourse([[0.02, 0.28 + 0.1 * p.rnd(), 0.01, 0.032], [at[0] * 0.75, y - 0.16, at[2] * 0.75, 0.027], [...at, 0.021]], 3), 7, "barkRough", { tone: 0.6, grain: 5 });
      p.clump(v3Add(at, [0, 0.02, 0]), [0.05, 0.05], 4, 5, 0.17, "yucca", [0, 0.6, 0]);
    }
    return p;
  },
  (p) => p.broadleaf({ leaf: "acacia", trunk: 0.036, clear: 0.12, crown: [0.52, 0.40], middle: 0.56, clumps: 15, twigs: 5, sprays: 4, size: 0.18, lean: 0.12, top: 0.6, thick: 0.7 }), // Saxaul
  (p) => p.bush({ leaf: "bush" }),
  (p) => p.bush({ leaf: "pine", spread: 1.0, clumps: 9, sprays: 6, size: 0.34 }), // Mountain pine
  (p) => p.bush({ leaf: "heath", spread: 0.9, clumps: 6, sprays: 5, size: 0.5 }),
  (p) => p.fronds("fern", 19, { width: 0.36, length: 1.05 }),
  (p) => p.bush({ leaf: "sage", spread: 0.8, clumps: 6, sprays: 6, size: 0.42 }),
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

const models = MODELS.map((build, i) => {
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
        view.setInt8(o + 15, s8(open * mix(0.32, 1, plant.openness(p))));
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
  const { crown, leaf, gloss, turns, least } = plants[0], { top, reach } = made[0], middle = top / 2;
  return {
    levels: made, gloss, turns, least,
    crown: [crown[0] * TALL, crown[1], crown[2] * TALL, crown[3]],
    mean: FOLIAGE[leaf] ? linear(FOLIAGE[leaf]) : [0.08, 0.11, 0.05],
    // Sphere around the model, for its pictures
    middle, radius: Math.hypot(middle, reach) * 1.02,
  };
});

// ---------------- Painting ----------------
compiled();
const leafAlbum = (() => {
  const vao = gl.createVertexArray(), plain = gl.createVertexArray(), buf = gl.createBuffer();
  gl.bindVertexArray(vao);
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  for (let k = 0; k < 4; k++) {
    gl.enableVertexAttribArray(k);
    gl.vertexAttribPointer(k, 4, gl.FLOAT, false, STROKE * 4, k * 16);
    gl.vertexAttribDivisor(k, 1);
  }
  const made = album(LEAF_PX, LEAF_PX, LAYERS.length, leafFinish, 1, Math.log2(LEAF_PX) + 1, gl.REPEAT, (k) => {
    if (k >= FIRST_BARK) {
      const { program, loc } = barkPainters[k - FIRST_BARK];
      gl.useProgram(program);
      gl.uniform1i(loc.uOctaves, 4);
      gl.bindVertexArray(plain);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      return;
    }
    const spray = new Spray(LAYERS[k], randomFrom(k + 11));
    SPRAYS[LAYERS[k]](spray);
    spray.strokes.sort((a, b) => a[0] - b[0]);
    gl.useProgram(leafPainter.program);
    gl.uniform1f(leafPainter.loc.uPx, LEAF_PX);
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(spray.strokes.flatMap((s) => s.slice(1))), gl.STREAM_DRAW);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, spray.strokes.length);
  });
  for (const v of [vao, plain]) gl.deleteVertexArray(v);
  gl.deleteBuffer(buf);
  for (const p of [leafPainter, ...barkPainters]) gl.deleteProgram(p.program);
  return made;
})();

// Their color, then their side (on an octahedron opened from the top), the share of the sky & the depth
const shots = (() => {
  const { program: p, loc: at } = shotPainter;
  const made = album(SHOT_PX * SHOT_TURNS, SHOT_PX * SHOT_TILTS.length, PICTURED, shotFinish, 2, 6, gl.CLAMP_TO_EDGE, (k) => {
    const m = models[k], level = m.levels[Math.min(1, m.levels.length - 1)];
    gl.useProgram(p);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, leafAlbum.color);
    gl.uniform1i(at.uLeaves, 0);
    gl.uniform2f(at.uKeep, FULL_SIZES, m.least);
    gl.uniform2f(at.uBall, m.middle, m.radius);
    gl.enable(gl.DEPTH_TEST);
    gl.bindVertexArray(level.vao);
    // Attributes of items are not read, but must point somewhere.
    for (let i = 4; i <= 7; i++) gl.disableVertexAttribArray(i);
    SHOT_TILTS.forEach((tilt, j) => {
      for (let i = 0; i < SHOT_TURNS; i++) {
        const a = (i / SHOT_TURNS) * 2 * Math.PI, e = (tilt * Math.PI) / 180;
        const toward = [Math.cos(a) * Math.cos(e), Math.sin(e), Math.sin(a) * Math.cos(e)], right = [Math.sin(a), 0, -Math.cos(a)];
        gl.uniform3fv(at.uToward, toward);
        gl.uniform3fv(at.uRight, right);
        gl.uniform3fv(at.uTop, v3Cross(toward, right));
        gl.viewport(i * SHOT_PX * 2, j * SHOT_PX * 2, SHOT_PX * 2, SHOT_PX * 2);
        gl.drawElements(gl.TRIANGLES, level.count, gl.UNSIGNED_SHORT, 0);
      }
    });
    for (let i = 4; i <= 7; i++) gl.enableVertexAttribArray(i);
  });
  gl.deleteProgram(p);
  return made;
})();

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
  gl.bufferData(gl.ARRAY_BUFFER, words, gl.DYNAMIC_DRAW);
  return { buf, words, runs, places: null, crowded: false };
}

const SIZE_OF = Float32Array.from({ length: 256 }, (_, b) => 0.1 * 2 ** (b / 28));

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
      const [x, y] = spot(i), k = (y | 0) * side + (x | 0), h = SIZE_OF[bytes[i * 16 + 9]], area = 3.14 * (models[kind].crown[1] * h) ** 2;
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
  if (s.places && s.exag === reliefExag) return s.places;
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
// Items are sorted by distance into steps, each drawn with the sprays that are left there. Ends of the steps, in
// distances up to which nothing is left out, then for stones in sizes, by level of detail
const STEPS = [1.45, 2.3, 3.6, Infinity];
const STONE_STEPS = [5, 14, Infinity, Infinity];
const keepAt = (away, least) => Math.max(least, Math.min(1, away ** -FEWER));
const GRASS_LEAST = 0.09;
const CAST_SIZES = 0.4; // shadows blur the leaves: fewer & larger sprays cast them
const nearBuf = gl.createBuffer();
const nearWords = STEPS.map(() => new Uint32Array(4 * 1024));

function pointItems(buf, start) {
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  gl.vertexAttribPointer(4, 2, gl.UNSIGNED_SHORT, true, SCATTER_BYTES, start);
  gl.vertexAttribPointer(5, 1, gl.FLOAT, false, SCATTER_BYTES, start + 4);
  gl.vertexAttribPointer(6, 3, gl.UNSIGNED_BYTE, true, SCATTER_BYTES, start + 9);
  gl.vertexAttribPointer(7, 4, gl.UNSIGNED_BYTE, true, SCATTER_BYTES, start + 12);
}

// Tiles with their middle & how far they are (m), the closest first
function tilesAround(tiles, cam, reliefExag, metre) {
  const seen = tiles.map((t) => {
    if (!t.entry.scatter.crowded) crowd(t.entry.scatter, (t.step * 0.7854) / metre);
    const mid = cubeToSphere(t.face, t.u0 + 0.5 * t.step, t.v0 + 0.5 * t.step);
    // Closest corner or middle, with the height of the ground
    const lift = 1.0 + t.entry.maxH * reliefExag;
    let near = Infinity;
    for (const [u, v] of [[0.5, 0.5], [0, 0], [1, 0], [0, 1], [1, 1]]) {
      const c = cubeToSphere(t.face, t.u0 + u * t.step, t.v0 + v * t.step);
      near = Math.min(near, Math.hypot(c[0] * lift - cam.camPos[0], c[1] * lift - cam.camPos[1], c[2] * lift - cam.camPos[2]));
    }
    return { t, mid, near: Math.max(0, near - 0.45 * t.step) / metre };
  });
  return seen.sort((a, b) => a.near - b.near);
}

const bindTo = (unit, kind, tex) => {
  gl.activeTexture(gl.TEXTURE0 + unit);
  gl.bindTexture(kind, tex);
};
// Units: 0 & 5 pictures, 1 rocks, 2 & 3 matter, 4 kinds of rock, 6 colors of the ground, 8 light
function startPlants({ program: p, loc: at }, viewProjRot, cam, reliefExag, metre) {
  gl.useProgram(p);
  gl.uniformMatrix4fv(at.uViewProjRot, false, viewProjRot);
  gl.uniform1f(at.uReliefScale, reliefExag);
  gl.uniform1f(at.uMetre, metre);
  gl.uniform3f(at.uLightDir, ...cam.lightDir);
  gl.uniform1f(at.uTime, (performance.now() / 1000) % 3600);
  if (plantPrograms.includes(p)) nearSun.lend(p);
  for (const [name, unit] of [["uLeaves", 0], ["uShots", 0], ["uRocks", 1], ["uMatColor", 2], ["uMatShape", 3], ["uKinds", 4], ["uLeafShape", 5], ["uShotShape", 5], ["uGround", 6], ["uLight", 8]]) gl.uniform1i(at[name], unit);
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
  bindTo(4, gl.TEXTURE_2D, t.entry.kinds || noKinds);
  bindTo(6, gl.TEXTURE_2D, t.entry.tex);
  bindTo(8, gl.TEXTURE_2D, t.entry.light || noRocks);
}
function settleKind(at, kind, metre, whole = false) {
  const m = models[kind], far = seenFrom(kind);
  // Grass has no picture: it stays whole as far as it is seen.
  gl.uniform3f(at.uRange, whole || isGrass(kind) ? 1e9 : isStone(kind) ? STONE_SIZES : NEAR_SIZES, (whole || isGrass(kind) ? far * 2 : NEAR_M) * metre, far * metre);
  gl.uniform2f(at.uKeep, isGrass(kind) ? GRASS_FULL_M : whole ? CAST_SIZES : FULL_SIZES, isGrass(kind) ? GRASS_LEAST : m.least);
  gl.uniform4f(at.uCrown, ...m.crown);
  gl.uniform3f(at.uLeafTone, ...m.mean);
  gl.uniform1f(at.uTurns, m.turns);
  gl.uniform1f(at.uGloss, m.gloss);
  gl.uniform1f(at.uSway, kind === 27 ? 0 : 0.006);
  gl.uniform2f(at.uBall, m.middle, m.radius);
  gl.uniform1f(at.uLayer, kind);
  gl.uniform1f(at.uLeafy, isStone(kind) ? 0 : 1);
}

// Whole models of the kinds for which `wanted` holds, those in view (`sight`) or in a shadow map (`holds`).
function drawWhole(shader, wanted, seen, viewProjRot, cam, reliefExag, metre, { holds = null, sight = null }) {
  const { loc: at } = shader;
  let drawn = false;
  startPlants(shader, viewProjRot, cam, reliefExag, metre);
  for (const s of seen) {
    let settled = false;
    const { words, runs } = s.t.entry.scatter;
    for (const { kind, first, count } of runs) {
      const reach = holds || isGrass(kind) ? seenFrom(kind) : NEAR_M;
      if (!wanted(kind) || s.near > reach) continue;
      const places = placesOf(s.t, s.mid, reliefExag), from = [0, 1, 2].map((k) => s.mid[k] - cam.camPos[k]);
      const m = models[kind], stony = isStone(kind), counts = STEPS.map(() => 0), found = [];
      for (let i = first; i < first + count; i++) {
        const x = places[i * 3] + from[0], y = places[i * 3 + 1] + from[1], z = places[i * 3 + 2] + from[2];
        const size = SIZE_OF[(words[i * 4 + 2] >>> 8) & 255];
        const limit = (holds || isGrass(kind) ? reach : Math.min(reach, size * (stony ? STONE_SIZES : NEAR_SIZES))) * metre;
        const d2 = x * x + y * y + z * z;
        if (d2 > limit * limit) continue;
        if (sight) {
          // Behind the camera or beside the view, but for the crowns that reach into it
          const wide = (isGrass(kind) ? 2.5 : 1.4 * size) * metre, deep = x * cam.camFwd[0] + y * cam.camFwd[1] + z * cam.camFwd[2] + wide;
          if (deep < 0 || Math.abs(x * cam.camRight[0] + y * cam.camRight[1] + z * cam.camRight[2]) > deep * sight + wide) continue;
        }
        if (holds && !holds([x + cam.camPos[0], y + cam.camPos[1], z + cam.camPos[2]], 1.3 * size * metre)) continue;
        const away = Math.sqrt(d2) / metre / (stony ? size : isGrass(kind) ? GRASS_FULL_M : size * (holds ? CAST_SIZES : FULL_SIZES));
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
      drawn = true;
      counts.forEach((n, step) => {
        if (!n) return;
        const level = m.levels[Math.min(step, m.levels.length - 1)];
        const least = isGrass(kind) ? GRASS_LEAST : m.least;
        gl.bindVertexArray(level.vao);
        gl.bindBuffer(gl.ARRAY_BUFFER, nearBuf);
        gl.bufferData(gl.ARRAY_BUFFER, nearWords[step], gl.STREAM_DRAW, 0, n * 4);
        pointItems(nearBuf, 0);
        // Half of the sprays cast a shadow: flecks of sun reach the ground of the woods.
        const part = holds ? 0.5 : 1;
        gl.drawElementsInstanced(gl.TRIANGLES, (step || holds) && !stony ? level.upTo((step ? keepAt(STEPS[step - 1], least) : 1) * 1.06 * part) : level.count, gl.UNSIGNED_SHORT, 0, n);
      });
    }
  }
  gl.activeTexture(gl.TEXTURE0);
  return drawn;
}

function drawPictured(shader, seen, viewProjRot, cam, reliefExag, metre) {
  const { loc: at } = shader;
  startPlants(shader, viewProjRot, cam, reliefExag, metre);
  bindTo(0, gl.TEXTURE_2D_ARRAY, shots.color);
  bindTo(5, gl.TEXTURE_2D_ARRAY, shots.shape);
  gl.bindVertexArray(shotVao);
  for (const s of seen) {
    let settled = false;
    for (const { kind, first, count } of s.t.entry.scatter.runs) {
      const reach = seenFrom(kind);
      if (isGrass(kind) || s.near > reach) continue;
      if (!settled) { settleTile(at, s, cam, reliefExag); settled = true; }
      settleKind(at, kind, metre);
      // Far away, half of them are enough to look like a wood.
      const drawn = Math.ceil(count * Math.max(0.5, Math.min(1.0, 1.25 - s.near / reach)));
      pointItems(s.t.entry.scatter.buf, first * SCATTER_BYTES);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, drawn);
    }
  }
  gl.activeTexture(gl.TEXTURE0);
}

const metreNow = () => 1 / (state.params.planet.radius_km * 1000);

function drawScatter(tiles, viewProjRot, cam, reliefExag) {
  if (!tiles.length || !state.showPlants) return;
  const metre = metreNow(), seen = tilesAround(tiles, cam, reliefExag, metre), sight = Math.tan((21 * Math.PI) / 180) * Math.max(1, canvas.width / Math.max(1, canvas.height)) * 1.02;
  gl.disable(gl.CULL_FACE);
  gl.enable(gl.SAMPLE_ALPHA_TO_COVERAGE);
  // Colors replace what lies behind, and the canvas becomes opaque wherever a tree stands.
  gl.enable(gl.BLEND);
  gl.blendFuncSeparate(gl.ONE, gl.ZERO, gl.ONE, gl.ONE);

  // 1. Whole models around the camera
  bindTo(2, gl.TEXTURE_2D_ARRAY, materials.color);
  bindTo(3, gl.TEXTURE_2D_ARRAY, materials.shape);
  bindTo(0, gl.TEXTURE_2D_ARRAY, leafAlbum.color);
  bindTo(5, gl.TEXTURE_2D_ARRAY, leafAlbum.shape);
  drawWhole(stoneProgram, isStone, seen, viewProjRot, cam, reliefExag, metre, { sight });
  drawWhole(leafProgram, (kind) => kind < FIRST_STONE, seen, viewProjRot, cam, reliefExag, metre, { sight });
  drawWhole(grassProgram, isGrass, seen, viewProjRot, cam, reliefExag, metre, { sight });

  // 2. Pictures of the others
  drawPictured(shotProgram, seen, viewProjRot, cam, reliefExag, metre);
  gl.disable(gl.BLEND);
  gl.disable(gl.SAMPLE_ALPHA_TO_COVERAGE);
  gl.enable(gl.CULL_FACE);
  gl.activeTexture(gl.TEXTURE0);
}

// Plants & stones drawn into the depth of a shadow map. `look` belongs to the light, for positions counted from the camera;
// `holds(place, radius)` tells what matters to the map; `whole` asks for the models themselves instead of their pictures.
// Returns whether some of what it drew moves with the wind.
function castPlants(tiles, look, cam, reliefExag, { whole, holds }) {
  if (!tiles.length) return false;
  const metre = metreNow(), inside = tilesAround(tiles, cam, reliefExag, metre).filter(({ t, mid }) => holds(
    v3Scale(mid, 1 + 0.5 * (t.entry.minH + t.entry.maxH) * reliefExag), 0.75 * t.step + 0.6 * (t.entry.maxH - t.entry.minH) * reliefExag + 40 * metre));
  if (whole) {
    bindTo(0, gl.TEXTURE_2D_ARRAY, leafAlbum.color);
    drawWhole(stoneCaster, isStone, inside, look, cam, reliefExag, metre, { holds });
    return drawWhole(leafCaster, (kind) => kind < FIRST_STONE, inside, look, cam, reliefExag, metre, { holds });
  }
  drawPictured(shotCaster, inside, look, cam, reliefExag, metre);
  return false;
}
