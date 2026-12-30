// WorldForge — close-up textures of rocks & soils, painted once by the graphics card at startup.
//
// Two arrays of seamless textures, one layer per kind of rock or soil:
// - color: how each point differs from the mean color of the material (x0.5), and its height;
// - shape: slope of the surface along x & y, how much sky it sees, and how dull it is.
// The color of the place comes from the tiles; these only bring the matter.
//
// "Dull" is the square of the width of the GGX lobe (roughness ^ 4) plus the square of the slope, halved. Once averaged
// by the mipmaps, what is left after taking off the square of the mean slope is the dullness of the matter & that of
// the slopes too small to be seen: relief lost with distance turns into roughness by itself.

const MATERIAL_RES = 1024; // half as much on modest graphics cards

// Every rock has its own texture: a recipe of the shader below & its settings, explained above each
// recipe. Colors are relative to that of the place. The order is that of `Rock` in rock.rs.
const ROCK_TEXTURES = (() => {
  const crystals = (a, b, share, tint) => ({ kind: 6, a, b, share, tint });
  const lava = (a, b, tint) => ({ kind: 7, a, b, tint });
  const beds = (a, b, share, tint) => ({ kind: 8, a, b, share, tint });
  const leaves = (a, b, weathering, tint) => ({ kind: 9, a, b, share: [0, 0, weathering, 0], tint });
  const stones = (a, b, share, tint) => ({ kind: 10, a, b, share, tint });
  const one = [1, 1, 1], black = [0.24, 0.24, 0.26], white = [1.45, 1.44, 1.4];
  return [
    /* Granite       */ crystals([92, 1, 1, 0], [0, 0.8, 1, 0], [0.42, 0.28, 0.14, 0], [[1.12, 0.92, 0.84], [1.26, 1.25, 1.22], black, [0.84, 0.86, 0.88]]),
    /* Granodiorite  */ crystals([120, 0.8, 1, 0], [0, 0.6, 1, 0], [0.58, 0.18, 0.20, 0], [[1.18, 1.18, 1.16], [0.92, 0.93, 0.95], black, [1.05, 0.98, 0.92]]),
    /* Diorite       */ crystals([134, 0.9, 0.5, 0], [0, 0.6, 1, 0], [0.50, 0.04, 0.42, 0], [[1.55, 1.55, 1.5], one, [0.36, 0.38, 0.38], [0.8, 0.85, 0.8]]),
    /* Gabbro        */ crystals([80, 1, 0.4, 0.2], [0, 0.7, 1.4, 0], [0.42, 0.40, 0.10, 0], [[1.5, 1.52, 1.48], [0.46, 0.52, 0.46], [0.75, 0.95, 0.65], [0.3, 0.3, 0.3]]),
    /* Syenite       */ crystals([64, 0.9, 1, 0.3], [0, 0.7, 1.3, 0], [0.74, 0.10, 0.12, 0], [[1.12, 0.96, 0.90], [1.2, 1.12, 1.06], [0.3, 0.32, 0.36], [0.85, 0.8, 0.85]]),
    /* Basalt        */ lava([11, 0.22, 0, 0.10], [0, 0, 0, 0.7], [one, one, one, [0.95, 1.15, 0.6]]),
    /* Dolerite      */ lava([5, 0, 0, 0.75], [0, 0, 0, 1], [one, one, one, [1.42, 1.38, 1.3]]),
    /* Andesite      */ lava([0, 0.18, 0.25, 0.85], [0, 0, 0.12, 0.7], [one, [0.88, 0.86, 0.9], [1.1, 1.06, 1.08], [1.6, 1.58, 1.5]]),
    /* Dacite        */ lava([0, 0.10, 0.45, 0.55], [0, 0, 0.18, 0.5], [one, [0.86, 0.86, 0.88], [1.12, 1.1, 1.08], [1.42, 1.4, 1.36]]),
    /* Rhyolite      */ lava([0, 0.05, 1, 0.25], [0.12, 0, 0, 0.4], [one, [0.74, 0.68, 0.68], [1.2, 1.16, 1.1], [1.25, 1.25, 1.25]]),
    /* Phonolite     */ lava([7, 0, 0.35, 0.35], [0.1, 0, 0, 0.6], [one, [0.88, 0.9, 0.88], [1.1, 1.12, 1.08], [1.4, 1.42, 1.38]]),
    /* Obsidian      */ lava([0, 0, 0.35, 0.05], [1, 0, 0, 0.1], [one, [0.7, 0.7, 0.75], [1.35, 1.25, 1.25], white]),
    /* Tuff          */ lava([0, 0.35, 0, 0.12], [0, 0.10, 0.45, 0.7], [one, [1.15, 1.13, 1.08], [0.72, 0.68, 0.64], [0.95, 0.72, 0.58]]),
    /* Ignimbrite    */ lava([6, 0.06, 0.15, 0.25], [0, 0.75, 0.10, 0.5], [one, [0.42, 0.40, 0.42], [1.28, 1.22, 1.14], [1.2, 1.18, 1.15]]),
    /* Scoria        */ lava([0, 0.95, 0, 0], [0, 0, 0.6, 0.3], [one, one, [1.25, 0.9, 0.8], [0.62, 0.62, 0.66]]),
    /* Conglomerate  */ stones([9, 1, 0.80, 0.9], [0.5, 0, 0.7, 0.2], [0.34, 0.26, 0.20, 0], [[0.94, 0.88, 0.8], [1.25, 1.22, 1.16], [0.72, 0.7, 0.72], [1.1, 0.78, 0.66]]),
    /* RedSandstone  */ beds([5, 0.7, 0.10, 0.7], [1, 0, 0, 0], [0.22, 0, 0.6, 0.7], [one, [1.2, 1.24, 1.26], [0.86, 0.80, 0.78], [1.14, 1.20, 1.22]]),
    /* Sandstone     */ beds([4, 0.8, 0.05, 0.9], [0.55, 0.06, 0, 0.12], [0.15, 0, 0.8, 1], [one, [0.90, 0.80, 0.68], [0.90, 0.86, 0.80], [1.10, 1.10, 1.08]]),
    /* Siltstone     */ beds([9, 0.9, 0.45, 0.8], [0.15, 0, 0.15, 0], [0.30, 0, 0.5, 0.7], [one, [0.86, 0.90, 0.92], [0.92, 0.9, 0.9], [1.08, 1.08, 1.08]]),
    /* Shale         */ beds([12, 0.6, 1, 0.6], [0, 0.04, 0, 0], [0.15, 0, 0.4, 0.5], [one, [0.74, 0.74, 0.78], one, [1.2, 0.9, 0.62]]),
    /* Clay          */ beds([3, 0.5, 0, 0.1], [0, 0, 1, 0], [0.42, 0, 0.3, 0], [one, [1.12, 0.94, 0.86], one, one]),
    /* Flysch        */ beds([13, 1.3, 0.25, 0.9], [0.1, 0, 0, 0], [0.52, 0.35, 0.6, 1], [[1.16, 1.12, 1.02], [0.62, 0.62, 0.66], [0.92, 0.92, 0.92], [1.06, 1.06, 1.06]]),
    /* Limestone     */ beds([4, 0.9, 0, 1], [0, 0, 0, 0.8], [0.10, 0, 1, 1], [one, [0.88, 0.88, 0.90], one, [1.15, 1.13, 1.08]]),
    /* Dolomite      */ beds([7, 1.2, 0, 1], [0, 0, 0.12, 1], [0.25, 0, 0.8, 1], [one, [1.08, 1.0, 0.90], one, one]),
    /* Chalk         */ beds([4, 0.5, 0, 0.5], [0, 0.34, 0.12, 0.15], [0.12, 0, 0.25, 0.8], [one, [0.92, 0.93, 0.92], one, [0.26, 0.26, 0.29]]),
    /* Marl          */ beds([7, 0.7, 0.30, 0.4], [0, 0, 0.45, 0], [0.35, 0, 0.3, 0.3], [one, [1.14, 1.13, 1.08], one, one]),
    /* Chert         */ beds([19, 1.4, 0, 1], [0, 0, 0.10, 0], [0.22, 0.45, 0.3, 1], [one, [0.52, 0.56, 0.58], one, one]),
    /* IronFormation */ beds([17, 1, 0, 0.3], [0, 0, 0, 0], [0.48, 0.55, 0.4, 0.7], [[1.12, 0.92, 0.84], [0.64, 0.88, 0.98], one, one]),
    /* Gypsum        */ leaves([9, 0.6, 0.5, 0.35], [0.7, 0, 0.45, 1], 0.4, [one, [0.84, 0.83, 0.82], [1.16, 1.16, 1.16], [1.32, 1.32, 1.3]]),
    /* RockSalt      */ crystals([34, 0.3, 0, 0], [0, 0.35, 2.4, 0], [0.45, 0.30, 0.15, 0], [[1.12, 1.12, 1.12], [1.02, 0.9, 0.88], [0.86, 0.84, 0.86], [1.2, 1.2, 1.2]]),
    /* Coal          */ beds([8, 0.9, 0.35, 0.8], [0, 0, 0.55, 0], [0.38, 0, 0.1, 1], [[0.8, 0.8, 0.82], [1.55, 1.55, 1.62], one, one]),
    /* Reef          */ stones([8, 1, 0.75, 0.7], [0, 1, 0.9, 0.3], [0.40, 0.30, 0.20, 0], [[0.96, 0.95, 0.92], [1.18, 1.16, 1.1], [0.84, 0.82, 0.76], [1.08, 1.0, 0.88]]),
    /* Slate         */ leaves([14, 0.30, 0.10, 1], [0.35, 0, 0, 0.2], 0.4, [one, [0.84, 0.86, 0.9], [1.1, 1.1, 1.08], [1.7, 1.68, 1.62]]),
    /* Schist        */ leaves([12, 0.5, 0.75, 0.75], [0.35, 0.10, 0.10, 1], 0.6, [one, [0.74, 0.74, 0.76], [1.25, 1.25, 1.2], [1.4, 1.36, 1.28]]),
    /* Gneiss        */ leaves([9, 0.9, 0.24, 0.05], [0.25, 0.35, 0, 0.7], 0.7, [[1.16, 1.12, 1.08], [0.52, 0.52, 0.55], [1.18, 1.14, 1.1], [1.36, 1.28, 1.2]]),
    /* Migmatite     */ leaves([5, 0.8, 0.6, 0], [1, 0.15, 0, 0.7], 0.6, [[1.2, 1.04, 0.98], [0.42, 0.42, 0.45], [1.2, 1.1, 1.06], [1.38, 1.22, 1.14]]),
    /* Quartzite     */ leaves([6, 0.25, 0.20, 0.22], [0.5, 0, 0, 1], 0.7, [one, [0.90, 0.86, 0.84], [1.08, 1.06, 1.06], [1.24, 1.24, 1.24]]),
    /* Marble        */ leaves([4, 0.35, 0.8, 0], [0.85, 0, 0, 0.6], 0.35, [[1.04, 1.04, 1.04], [0.80, 0.82, 0.86], [1.06, 1.05, 1.02], [0.52, 0.55, 0.60]]),
    /* Amphibolite   */ leaves([15, 0.6, 0.30, 0.20], [0.2, 0.12, 0, 0.8], 0.6, [[1.2, 1.22, 1.18], [0.66, 0.70, 0.68], [1.4, 1.4, 1.34], [1.5, 1.45, 1.35]]),
    /* Greenstone    */ leaves([5, 0.45, 0.45, 0.10], [0.55, 0.20, 0.25, 0.3], 0.7, [one, [0.74, 0.82, 0.76], [1.12, 1.3, 1.0], [1.45, 1.5, 1.2]]),
    /* Serpentinite  */ leaves([5, 0.40, 0.6, 0], [0.75, 0, 0.45, 0.1], 0.3, [one, [0.58, 0.64, 0.60], [1.18, 1.34, 1.12], [1.7, 1.85, 1.6]]),
    /* Eclogite      */ crystals([98, 0.9, 0.2, 0.3], [0.45, 0.5, 1.2, 0], [0.62, 0.28, 0.10, 0], [[0.78, 1.10, 0.76], [0.60, 0.92, 0.62], [1.3, 1.35, 1.2], [1.25, 0.66, 0.60]]),
    /* Granulite     */ crystals([112, 0.9, 0.4, 0.9], [0.30, 0.6, 1, 0], [0.46, 0.34, 0.20, 0], [[1.24, 1.2, 1.14], [0.70, 0.68, 0.68], [0.46, 0.44, 0.44], [1.16, 0.74, 0.68]]),
    /* Alluvium      */ stones([13, 1, 0.46, 0.7], [0.15, 0, 0, 0.5], [0.40, 0.30, 0.18, 0], [[1, 0.98, 0.94], [1.2, 1.2, 1.18], [0.74, 0.76, 0.8], [1.08, 0.9, 0.78]]),
    /* Sand          */ { kind: 5 },
    /* Till          */ stones([6, 0.25, 0.44, 1], [0, 0, 0.2, 0.8], [0.34, 0.30, 0.22, 0], [[0.96, 0.95, 0.92], [1.22, 1.2, 1.16], [0.66, 0.68, 0.72], [1.12, 0.96, 0.88]]),
    /* Ooze          */ beds([2, 0.2, 0, 0], [0, 0, 0.12, 0], [0.2, 0, 0, 0], [one, [1.06, 1.03, 0.98], one, one]),
    /* Peridotite    */ crystals([76, 1.2, 0.3, 0], [0, 0.9, 1.2, 0], [0.66, 0.18, 0.12, 0], [[1.02, 1.14, 0.76], [1.25, 1.3, 0.95], [0.46, 0.46, 0.4], [1.2, 0.86, 0.5]]),
  ];
})();
const GRASS_LAYER = ROCK_TEXTURES.length; // 48, then soil & stones, then the walls of karst: known by app.js
const PLAIN = [[1, 1, 1], [0.86, 0.86, 0.88], [1.08, 1.08, 1.06], [1.15, 1.15, 1.12]];
const wall = (a, b, weathering) => ({ kind: 11, a, b, share: [0, 0, weathering, 0], tint: PLAIN });
const MATERIALS = [
  ...ROCK_TEXTURES, { kind: 3 }, { kind: 4 },
  // Walls of 70 m & more: karst full of caves, tall slabs of granite, folded leaves, then what is more
  // broken than the slabs, limestone in steps, prisms of lava, and thin beds
  /* 50 */ wall([4, 2, 0.75, 3], [0.9, 0.6, 0.30, 1], 1),
  /* 51 */ wall([4, 1, 0.55, 0], [0, 0.8, 0.45, 1], 1),
  /* 52 */ { kind: 9, a: [6, 0.35, 0.16, 0.35], b: [0.15, 0, 0, 0], share: [0, 0, 1, 0], tint: PLAIN },
  /* 53 */ wall([5, 3, 0.9, 2], [0, 1, 0.50, 1], 1),
  /* 54 */ wall([4, 5, 0.6, 5], [0.35, 0.7, 0.24, 0.8], 1),
  /* 55 */ { kind: 12, a: [42, 3, 0, 0], b: [0, 0, 0, 0], share: [0, 0, 0.8, 0], tint: PLAIN },
  /* 56 */ wall([4, 9, 0.8, 8], [0, 0.5, 0.25, 0.6], 0.8),
];
const MATERIAL_COUNT = MATERIALS.length;
// Crystals, bubbles, prisms & pebbles have one size: seen at the scale of a hillside, their rock shows
// how it breaks into walls instead.
const LARGE_LAYERS = MATERIALS.map(({ kind }, k) => {
  const own = { 5: 55, 6: 53, 10: 55, 15: 53, 24: 50, 29: 51, 31: 50, 19: 56, 21: 56, 26: 56, 27: 56, 18: 56, 25: 56, 38: 52, 36: 53, 40: 53, 43: 49, 45: 49 };
  return own[k] ?? (kind === 6 ? 51 : kind === 7 ? 53 : kind === 8 && k !== 20 && k !== 46 ? 54 : kind === 9 && k < 48 ? 52 : k);
});

// Rocks that shine: glass, mica, coal, sealed or polished grain. The others are as rough as any broken stone.
const ROUGHNESS = { 9: 0.76, 10: 0.74, 11: 0.24, 26: 0.52, 28: 0.55, 29: 0.42, 30: 0.42, 32: 0.60, 33: 0.56, 36: 0.62, 37: 0.70, 40: 0.48, 46: 0.55 };

const MATERIAL_VS = `#version 300 es
void main() {
  vec2 p = vec2(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0);
  gl_Position = vec4(p, 0.0, 1.0);
}`;

const MATERIAL_FS = `precision highp float;
precision highp int;
uniform float uRes;
layout(location = 0) out vec4 outColor;
layout(location = 1) out vec4 outHeight; // on 24 bits, for smooth slopes, and the roughness
float rough = 0.86; // of the surface, 0 for a mirror & 1 for chalk; recipes change it

uint mixBits(uint h) {
  h = (h ^ (h >> 15)) * 0x2C1B3C6Du;
  h = (h ^ (h >> 12)) * 0x297A2D39u;
  return h ^ (h >> 15);
}
// Counted from 0 again after "per" cells
uvec2 wrap(ivec2 c, ivec2 per) { return uvec2(c + per * 8) % uvec2(per); }
vec3 hash3(ivec2 c, ivec2 per, uint salt) {
  uvec2 p = wrap(c, per);
  uint h = mixBits(p.x * 0x9E3779B1u ^ p.y * 0x85EBCA6Bu ^ salt * 0xC2B2AE35u);
  uint k = mixBits(h + 0x6C8E9CF5u);
  return vec3(float(h >> 8), float(k >> 8), float(mixBits(k + 77u) >> 8)) / 16777216.0;
}

// Two gradient noises that repeat every "per" cells, in about [-1, 1]. The four corners are worked out at
// once: the shader is much shorter, and compiled as much faster.
vec2 noise2(vec2 p, ivec2 per, uint salt) {
  ivec2 i = ivec2(floor(p));
  vec2 f = p - vec2(i);
  vec2 w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  uvec2 a = wrap(i, per), b = wrap(i + 1, per);
  uvec4 h = uvec4(a.x, b.x, a.x, b.x) * 0x9E3779B1u ^ uvec4(a.y, a.y, b.y, b.y) * 0x85EBCA6Bu ^ salt * 0xC2B2AE35u;
  h = (h ^ (h >> 15)) * 0x2C1B3C6Du;
  h = (h ^ (h >> 12)) * 0x297A2D39u;
  vec4 turn = vec4(h >> 16) * (6.2831853 / 65536.0), other = vec4(h & 65535u) * (6.2831853 / 65536.0);
  vec4 x = f.x - vec4(0.0, 1.0, 0.0, 1.0), y = f.y - vec4(0.0, 0.0, 1.0, 1.0);
  vec4 weight = vec4(1.0 - w.x, w.x, 1.0 - w.x, w.x) * vec4(1.0 - w.y, 1.0 - w.y, w.y, w.y) * 1.5;
  return vec2(dot(cos(turn) * x + sin(turn) * y, weight), dot(cos(other) * x + sin(other) * y, weight));
}
float noise(vec2 p, ivec2 per, uint salt) { return noise2(p, per, salt).x; }
vec2 fbm2(vec2 uv, ivec2 per, int octaves, float gain, uint salt) {
  vec2 sum = vec2(0.0);
  float amp = 1.0, norm = 0.0;
  for (int k = 0; k < octaves; k++) {
    sum += noise2(uv * vec2(per), per, salt + uint(k)) * amp;
    norm += amp;
    amp *= gain;
    per *= 2;
  }
  return sum / norm;
}
float fbm(vec2 uv, ivec2 per, int octaves, float gain, uint salt) { return fbm2(uv, per, octaves, gain, salt).x; }
// Distance to the closest point & to the edge between cells; and what is random about the cell
struct Cell { float d; float edge; vec3 id; vec2 to; };
Cell cells(vec2 uv, ivec2 per, uint salt) {
  vec2 p = uv * vec2(per);
  ivec2 i = ivec2(floor(p));
  float a = 9.0, b = 9.0;
  Cell c;
  for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
    ivec2 at = i + ivec2(x, y);
    vec3 h = hash3(at, per, salt);
    vec2 to = vec2(at) + 0.1 + 0.8 * h.xy - p;
    float d = length(to);
    if (d < a) { b = a; a = d; c.id = hash3(at, per, salt + 50u); c.to = to; }
    else if (d < b) b = d;
  }
  c.d = a;
  c.edge = b - a;
  return c;
}

// Fissures along the zero line of a noise: they wander, fork, and die out where "where" is low
float fissure(float n, float width, float where) {
  return (1.0 - smoothstep(0.0, width, abs(n))) * smoothstep(-0.05, 0.30, where);
}

// ---- Broken rock. Heights are counted in 25ths of the width of the texture. ----
#if KIND >= 6
// Rock split along straight joints: each piece is flat, with its own height & tilt.
struct Piece {
  float h;
  float over; // how high it stands over the piece across the closest joint
  float edge; // distance to this joint, in widths of the texture
  float open; // what is random about this joint
  vec3 id;
  vec2 to; // from the middle of the piece, in cells
};
// p is counted in cells, "size" is that of a cell; "loose" how uneven the pieces are, "tilt" their steepest slopes
Piece pieces(vec2 p, ivec2 per, vec2 size, vec2 loose, vec2 tilt, float deep, uint salt) {
  ivec2 i = ivec2(floor(p)), ia = i, ib = i;
  float a = -99.0, b = -99.0;
  vec2 ca = p, cb = p;
  for (int k = 0; k < 9; k++) {
    ivec2 at = i + ivec2(k % 3 - 1, k / 3 - 1);
    vec3 h = hash3(at, per, salt);
    vec2 c = vec2(at) + 0.5 + loose * (h.xy - 0.5);
    float v = 0.35 * h.z - dot(p - c, p - c);
    if (v > a) { b = a; cb = ca; ib = ia; a = v; ca = c; ia = at; }
    else if (v > b) { b = v; cb = c; ib = at; }
  }
  vec3 r = hash3(ia, per, salt + 7u), s = hash3(ib, per, salt + 7u);
  vec2 lean = tilt * size * 25.0;
  Piece o;
  o.id = r;
  o.to = p - ca;
  o.h = deep * (r.x - 0.5) + dot(p - ca, lean * (r.yz * 2.0 - 1.0));
  o.over = o.h - deep * (s.x - 0.5) - dot(p - cb, lean * (s.yz * 2.0 - 1.0));
  o.edge = (a - b) / (2.0 * length((ca - cb) / size));
  o.open = fract((r.y + s.y) * 7.0);
  return o;
}
struct Broken { float h; float crack; float worn; vec3 slab; vec3 block; float shards; };
// Slabs, the blocks they split into & the shards of the most broken ones. The joints of the small ones
// stop against those of the large ones, and open cracks taper off. "split" is how many blocks fit in a slab.
Broken fracture(vec2 uv, ivec2 per, vec2 split, vec2 loose, vec2 tilt, float shatter, float gaping, uint salt) {
  vec2 ragged = fbm2(uv, ivec2(19), 4, 0.6, salt);
  vec2 size = 1.0 / vec2(per);
  Piece a = pieces((uv + 0.006 * ragged) * vec2(per), per, size, loose, tilt, 2.4 * min(size.x, size.y) / 0.25, salt + 10u);
  const ivec2 many = ivec2(8192);
  // Each slab splits along its own slanted joints.
  vec2 along = (a.to + 0.004 * ragged / size) * split;
  along.x += (a.id.y - 0.5) * 1.6 * along.y;
  Piece b = pieces(along + floor(a.id.xy * 64.0) * 16.0, many, size / split, loose, tilt * 0.8, 0.8 * min(size.x, size.y) / 0.25, salt + 20u);
  vec2 third = vec2(2.6, 2.2);
  Piece c = pieces((b.to + 0.003 * ragged * split / size) * third + floor(b.id.xy * 64.0) * 16.0, many, size / split / third, loose, tilt * 0.8, 0.45 * min(size.x, size.y) / 0.25, salt + 30u);
  float where = fbm(uv, ivec2(4), 3, 0.5, salt + 40u);
  Broken o;
  // Some slabs stay whole while their neighbors fall to pieces.
  float split1 = shatter * smoothstep(-0.35, 0.15, where + 0.8 * (a.id.z - 0.5));
  o.shards = shatter * smoothstep(0.0, 0.45, where + 0.9 * (b.id.z - 0.5));
  float shy = 0.30 + 0.70 * split1;
  o.h = a.h + b.h * shy + c.h * o.shards;
  float wide = smoothstep(-0.25, 0.45, fbm(uv, ivec2(7), 3, 0.5, salt + 50u));
  float ga = step(0.55, a.open) * (1.0 - smoothstep(0.0, 0.0065 * wide + 1e-4, a.edge));
  float gb = step(0.80, b.open) * split1 * (1.0 - smoothstep(0.0, 0.0040 * wide + 1e-4, b.edge));
  float gc = step(0.88, c.open) * o.shards * (1.0 - smoothstep(0.0, 0.0026 * wide + 1e-4, c.edge));
  o.crack = max(max(ga, gb), gc) * gaping;
  o.h -= 0.8 * o.crack;
  // Pale worn edges above the joints, dirt & shade below them
  o.worn = clamp(a.over * 2.0, -1.0, 1.0) * exp(-a.edge / 0.0045) + clamp(b.over * 3.0, -1.0, 1.0) * shy * exp(-b.edge / 0.0030) * 0.8
    + clamp(c.over * 4.0, -1.0, 1.0) * o.shards * exp(-c.edge / 0.0020) * 0.6;
  o.slab = a.id;
  o.block = b.id;
  return o;
}
// Dark films left by the water that seeps out of a joint & runs down the wall
float streaks(vec2 uv, int across, uint salt) {
  float x = uv.x * float(across) + 0.35 * fbm(uv, ivec2(5, 3), 4, 0.5, salt), k = floor(x), most = 0.0;
  for (int i = -1; i <= 1; i++) {
    vec3 r = hash3(ivec2(int(k) + i, 0), ivec2(across, 1), salt + 9u), s = hash3(ivec2(int(k) + i, 1), ivec2(across, 2), salt + 11u);
    float below = fract(r.y - uv.y), reach = 0.25 + 0.65 * r.z, wide = (0.10 + 0.55 * s.x) * (1.0 - 0.6 * below / reach);
    float side = abs(x - k - float(i) - 0.5 - 0.5 * (r.x - 0.5));
    most = max(most, (1.0 - smoothstep(0.35 * wide, wide, side)) * smoothstep(0.0, 0.02, below) * (1.0 - smoothstep(0.15 * reach, reach, below)) * step(0.4, s.y) * (0.5 + 0.5 * s.z));
  }
  return most * (0.70 + 0.55 * noise(uv * vec2(float(across * 9), 3.0), ivec2(across * 9, 3), salt + 13u));
}
// Color of a broken rock: gray skin of old faces, ochre or pale ones where a slab has fallen, lichens & streaks
vec3 patina(vec2 uv, Broken k, float amount, uint salt) {
  float zone = fbm(uv, ivec2(3, 2), 4, 0.5, salt) + 0.40 * (k.slab.y - 0.5) + 0.28 * (k.block.y - 0.5);
  float fresh = smoothstep(0.12, 0.26, zone), old = smoothstep(-0.02, -0.22, zone);
  float grit = fbm(uv, ivec2(110), 3, 0.65, salt + 10u);
  float lichen = smoothstep(0.10, 0.34, fbm(uv, ivec2(18), 6, 0.62, salt + 20u)) * (1.0 - fresh);
  vec3 c = vec3(1.0 + 0.10 * grit + 0.12 * (k.block.x - 0.5) + 0.08 * (k.slab.x - 0.5));
  c *= mix(vec3(1.0), mix(vec3(1.16, 1.01, 0.85), vec3(1.20, 1.17, 1.12), step(0.62, k.block.z)), 0.7 * fresh * amount);
  c *= mix(vec3(1.0), vec3(0.79, 0.81, 0.82), 0.8 * old * amount);
  c *= mix(vec3(1.0), vec3(0.72, 0.75, 0.70), 0.45 * lichen * amount);
  // Large walls only show thin ones: wide ones would smear whole hillsides.
  float seep = min((KIND >= 11 ? 0.45 : 1.0) * streaks(uv, KIND >= 11 ? 31 : 9, salt + 30u) + 0.5 * streaks(uv, 23, salt + 60u), 1.0) * amount;
  c *= mix(vec3(1.0), vec3(0.52, 0.53, 0.55), 0.70 * seep);
  c *= 1.0 + 0.18 * k.worn;
  // Water polishes its way down, fresh breaks are flat, lichens like felt.
  rough = clamp(rough + 0.10 * lichen - 0.10 * fresh + 0.06 * grit, 0.0, 1.0) * (1.0 - 0.45 * seep);
  return c * (1.0 - 0.6 * k.crack);
}
#endif

// Color relative to the mean, and height
// Tufts of blades lying in every direction, the upper ones over the lower ones
#if KIND == 3
vec4 material(vec2 uv) {
  float patchy = fbm(uv, ivec2(4), 5, 0.55, 301u);
  float best = 0.12 + 0.10 * fbm(uv, ivec2(60), 3, 0.6, 305u);
  vec3 c = vec3(0.50, 0.46, 0.40) * (1.0 + 0.5 * fbm(uv, ivec2(70), 3, 0.6, 307u));
  rough = 0.95;
  for (int layer = 0; layer < 7; layer++) {
    ivec2 per = ivec2(44 + layer * 7);
    vec2 p = uv * vec2(per);
    ivec2 i = ivec2(floor(p));
    for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
      ivec2 at = i + ivec2(x, y);
      vec3 a = hash3(at, per, 320u + uint(layer)), b = hash3(at, per, 340u + uint(layer));
      vec2 to = p - vec2(at) - a.xy;
      float turn = a.z * 6.2831853;
      vec2 along = vec2(cos(turn), sin(turn));
      float t = dot(to, along) / 0.95; // from root to tip
      if (t < 0.0 || t > 1.0) continue;
      float side = dot(to, vec2(-along.y, along.x)) - (b.x - 0.5) * 0.7 * t * t;
      float width = 0.075 * (1.0 - t) * (0.6 + 0.8 * b.y) + 0.012;
      float cover = 1.0 - smoothstep(0.6 * width, width, abs(side));
      float high = (0.25 + 0.10 * float(layer)) * (0.45 + 0.55 * t) * (0.8 + 0.4 * b.z);
      if (cover > 0.5 && high > best) {
        best = high;
        float light = 0.66 + 0.56 * t * (0.7 + 0.6 * b.z) + 0.34 * patchy;
        vec3 fresh = vec3(0.96, 1.02, 0.86), straw = vec3(1.42, 1.18, 0.98);
        c = light * mix(fresh, straw, smoothstep(0.45, 1.0, b.y + 0.7 * patchy));
        rough = 0.62 + 0.2 * b.y; // waxy when green
      }
    }
  }
  return vec4(c, clamp(best, 0.0, 1.0));
}
#endif

#if KIND == 4
vec4 material(vec2 uv) {
  float lumps = fbm(uv, ivec2(7), 7, 0.6, 401u);
  float grit = fbm(uv, ivec2(140), 3, 0.7, 407u);
  float h = 0.35 + 0.22 * lumps + 0.07 * grit;
  vec3 c = vec3(1.0 + 0.30 * lumps + 0.28 * grit) * mix(vec3(1.06, 0.99, 0.90), vec3(0.94, 1.0, 1.04), smoothstep(-0.4, 0.4, fbm(uv, ivec2(5), 3, 0.5, 411u)));
  // Stones of three sizes, half buried; small ones do not lie on the large ones
  float taken = 0.0;
  rough = 0.95;
  for (int k = 0; k < 3; k++) {
    ivec2 per = ivec2(k == 0 ? 15 : (k == 1 ? 38 : 90));
    Cell s = cells(uv + 0.004 * vec2(lumps, grit), per, 420u + uint(k) * 5u);
    float size = 0.16 + 0.26 * s.id.x;
    // Worn blocks with a few flat sides
    float turn = s.id.y * 6.2831853, reach = 0.0;
    for (int j = 0; j < 5; j++) {
      float a = turn + float(j) * 1.2566 + 0.5 * sin(float(j) * 2.4 + s.id.x * 9.0);
      reach = max(reach, dot(s.to, vec2(cos(a), sin(a))));
    }
    float angular = 0.55 * (reach * 1.12 - s.d);
    float in01 = 1.0 - smoothstep(size - 0.05, size, s.d + angular);
    if (s.id.z > (k == 0 ? 0.62 : 0.45) && in01 > 0.0 && taken < 0.5) {
      float dome = sqrt(max(1.0 - s.d * s.d / (size * size * 1.3), 0.0));
      float amp = k == 0 ? 0.42 : (k == 1 ? 0.24 : 0.12);
      h = mix(h, 0.33 + amp * dome, in01);
      vec3 stone = vec3(0.82 + 0.62 * s.id.y + 0.20 * grit) * mix(vec3(1.0, 0.98, 0.94), vec3(0.92, 0.98, 1.06), s.id.x);
      c = mix(c, stone, in01);
      taken = max(taken, in01);
      rough = mix(rough, 0.72 + 0.15 * s.id.x, in01);
    } else {
      // Dark contact at the foot of the stone
      c *= 1.0 - 0.10 * (1.0 - smoothstep(size, size + 0.12, s.d)) * step(0.62, s.id.z);
    }
  }
  return vec4(c, h);
}
#endif

#if KIND == 5
vec4 material(vec2 uv) {
  float bend = fbm(uv, ivec2(4, 3), 4, 0.42, 501u);
  float wave = sin(6.2831853 * (uv.y * 46.0 + 3.0 * bend + 0.5 * noise(uv * vec2(9.0, 12.0), ivec2(9, 12), 505u)));
  float ripple = 0.5 + 0.5 * wave + 0.18 * cos(2.0 * asin(clamp(wave, -1.0, 1.0)));
  float strength = 0.55 + 0.45 * smoothstep(-0.4, 0.3, fbm(uv, ivec2(4), 3, 0.5, 510u));
  float grain = hash3(ivec2(uv * uRes), ivec2(uRes), 515u).x - 0.5;
  float swell = fbm(uv, ivec2(4), 5, 0.5, 520u);
  rough = 0.90 + 0.12 * grain;
  float h = 0.35 + 0.22 * ripple * strength + 0.14 * swell + 0.015 * grain;
  vec3 c = vec3(1.0 + 0.10 * (ripple - 0.5) * strength + 0.10 * swell + 0.20 * grain);
  return vec4(c, h);
}
#endif

// ---- Recipes shared by several rocks, told apart by the uniforms (see ROCK_TEXTURES) ----
#if KIND >= 6
uniform uint uSeed;
uniform vec4 uA;
uniform vec4 uB;
uniform vec4 uShare; // of the first three minerals; the fourth one is the rest
uniform vec3 uTint[4];
uniform float uRough; // see ROUGHNESS

vec3 pick(float r) {
  if (r < uShare.x) return uTint[0];
  if (r < uShare.x + uShare.y) return uTint[1];
  return r < uShare.x + uShare.y + uShare.z ? uTint[2] : uTint[3];
}
#endif

// Crystals. uA: grains across, joints, peeling shells, stretch of the grains; uB: garnets, weathering, relief of the grains
#if KIND == 6
vec4 material(vec2 uv) {
  Broken k = fracture(uv, ivec2(3, 2), vec2(2.0, 2.3), vec2(0.9), vec2(0.30, 0.22), 0.55 * uA.y, uA.y, uSeed);
  // Granite peels off in thin shells, whose edges run across the slabs.
  float peel = fbm(uv, ivec2(3), 5, 0.42, uSeed + 200u) * 2.6, shell = fract(peel);
  float lip = (1.0 - smoothstep(0.0, 0.05, shell)) * uA.z;
  float h = k.h + 0.45 * fbm(uv, ivec2(5), 4, 0.5, uSeed + 210u) + 0.5 * uA.z * (floor(peel) + smoothstep(0.0, 0.05, shell));
  ivec2 per = ivec2(uA.x * 1.5, uA.x * 1.5 * (1.0 + uA.w));
  vec2 g = uv + 0.5 / uA.x * noise2(uv * uA.x * 0.5, ivec2(uA.x * 0.5), uSeed + 60u);
  Cell big = cells(g, per, uSeed + 70u), small = cells(g, per * 2 + 1, uSeed + 180u);
  float fine = step(0.45, big.id.y);
  vec3 grain = mix(pick(big.id.x) * (0.90 + 0.22 * big.id.z), pick(small.id.x) * (0.90 + 0.22 * small.id.z), fine);
  // Faces of the crystals catch the light in their own way.
  grain *= 1.0 + 0.10 * dot(normalize(big.to + 1e-4), vec2(cos(big.id.z * 6.28), sin(big.id.z * 6.28))) * (1.0 - fine);
  float rim = 1.0 - smoothstep(0.0, 0.10, mix(big.edge, small.edge, fine));
  // Flakes of mica & clean faces shine among duller grains.
  rough += 0.08 - 0.30 * smoothstep(0.7, 0.3, grain.g) - 0.22 * step(0.72, fract(big.id.z * 7.0)) * (1.0 - fine);
  vec3 c = mix(vec3(1.0), grain, 0.75) * patina(uv, k, uB.y, uSeed + 100u) * (1.0 - 0.10 * rim) * (1.0 - 0.20 * lip);
  h += uB.z * (0.016 * dot(grain, vec3(0.333)) - 0.010 * rim);
  if (uB.x > 0.0) {
    Cell red = cells(uv, ivec2(46), uSeed + 300u);
    float size = 0.14 + 0.22 * red.id.x, in01 = (1.0 - smoothstep(size - 0.05, size, red.d)) * step(1.0 - uB.x, red.id.y);
    c = mix(c, uTint[3] * (0.75 + 0.6 * smoothstep(size, 0.0, length(red.to - 0.06))), in01);
    h += 0.05 * in01;
  }
  return vec4(c, h);
}
#endif

// Lavas & ashes. uA: prisms across, bubbles, bands of flow, crystals; uB: glass, flattened pumice, chunks, weathering
#if KIND == 7
vec4 material(vec2 uv) {
  vec2 bend = fbm2(uv, ivec2(3), 5, 0.5, uSeed);
  vec2 p = uv + 0.05 * bend;
  float dull = 1.0 - 0.85 * uB.x;
  float mass = fbm(p, ivec2(5), 6, 0.5, uSeed + 10u);
  Broken k = fracture(uv, ivec2(4, 4), vec2(2.4), vec2(0.9), vec2(0.36), 0.85, dull, uSeed + 400u);
  // Prisms already have their joints.
  if (uA.x > 0.0) { k.h *= 0.25; k.worn *= 0.3; k.crack *= 0.3; }
  float h = k.h * dull + 0.35 * mass;
  vec3 c = patina(uv, k, uB.w, uSeed + 420u);
  if (uA.x > 0.0) {
    // Prisms of cooled lava side by side, broken across here & there
    float x = uv.x * uA.x + 0.45 * fbm(uv, ivec2(2, 2), 4, 0.45, uSeed + 30u);
    float first = floor(x), best = 9.0, col = 0.0, wide = 1.0;
    for (int i = -1; i <= 1; i++) {
      float at = first + float(i), e = at + 0.55 * hash3(ivec2(int(at), 0), ivec2(uA.x, 1), uSeed + 35u).x;
      if (x >= e) { col = at; best = x - e; wide = at + 1.0 + 0.55 * hash3(ivec2(int(at) + 1, 0), ivec2(uA.x, 1), uSeed + 35u).x - e; }
    }
    float f = best / wide, side = min(f, 1.0 - f) * wide;
    vec3 id = hash3(ivec2(int(col), 1), ivec2(uA.x, 2), uSeed + 36u);
    float y = uv.y * 7.0 + id.y * 7.0 + 0.10 * mass, row = floor(y);
    vec3 cut = hash3(ivec2(int(col), int(row)), ivec2(uA.x, 7), uSeed + 37u);
    float across = (1.0 - smoothstep(0.0, 0.030, min(fract(y), 1.0 - fract(y)))) * step(0.6, cut.x);
    float joint = 1.0 - smoothstep(0.0, 0.05, side);
    // Two or three flat sides of a hexagon face us, sharp where they meet.
    float turn = 0.22 + 0.56 * id.x, sides = f < turn ? f / turn : (1.0 - f) / (1.0 - turn);
    h += wide * 25.0 / uA.x * 0.42 * min(sides, 0.72 + 0.28 * id.z) + 0.9 * (id.z - 0.5) + 0.5 * (cut.y - 0.5) - 0.8 * joint - 0.3 * across;
    c *= (0.88 + 0.24 * id.y) * (0.94 + 0.12 * cut.z) * (1.0 - 0.45 * joint) * (1.0 - 0.28 * across);
  }
  if (uA.z > 0.0) {
    float y = fbm(p + 0.03 * bend.yx, ivec2(2, 17), 5, 0.58, uSeed + 50u);
    float line = sin(y * 46.0 + 9.0 * bend.x);
    c = mix(c, c * mix(uTint[1], uTint[2], smoothstep(-0.5, 0.5, line)), uA.z * smoothstep(-0.5, 0.2, fbm(uv, ivec2(4), 3, 0.5, uSeed + 58u) + 0.2));
    h += 0.10 * line * uA.z * dull;
  }
  if (uB.y > 0.0) {
    Cell lens = cells(p, ivec2(17, 62), uSeed + 80u);
    float in01 = (1.0 - smoothstep(0.26, 0.36, lens.d + 0.10 * mass)) * step(1.0 - uB.y, lens.id.x);
    c = mix(c, uTint[lens.id.y > 0.5 ? 1 : 2] * (0.9 + 0.3 * lens.id.z), 0.85 * in01);
    h -= 0.12 * in01;
  }
  if (uB.z > 0.0) {
    for (int k = 0; k < 3; k++) {
      Cell chunk = cells(uv + 0.006 * bend, ivec2(k == 0 ? 13 : (k == 1 ? 31 : 73)), uSeed + 100u + uint(k) * 60u);
      float size = 0.12 + 0.30 * chunk.id.x;
      float in01 = (1.0 - smoothstep(size - 0.06, size, chunk.d + 0.08 * noise(uv * 90.0, ivec2(90), uSeed + 109u))) * step(1.0 - uB.z, chunk.id.y);
      c = mix(c, uTint[chunk.id.z > 0.5 ? 2 : 3] * (0.8 + 0.4 * chunk.id.x), 0.8 * in01);
      h += (k == 0 ? 0.50 : 0.18) * in01;
    }
  }
  if (uA.y > 0.0) {
    for (int k = 0; k < 3; k++) {
      Cell hole = cells(uv + 0.01 * bend, ivec2(k == 0 ? 24 : (k == 1 ? 57 : 121)), uSeed + 330u + uint(k) * 60u);
      float size = 0.10 + 0.34 * hole.id.x * hole.id.x, in01 = (1.0 - smoothstep(0.6 * size, size, hole.d)) * step(1.0 - uA.y, hole.id.y);
      h -= (k == 0 ? 0.35 : 0.14) * in01;
      c *= 1.0 - 0.35 * in01;
      rough = mix(rough, 0.95, in01);
    }
  }
  if (uA.w > 0.0) {
    // Crystals grown in the lava before it froze: small tilted laths
    Cell lath = cells(uv, ivec2(74), uSeed + 540u);
    float turn = lath.id.z * 3.14159;
    vec2 q = vec2(dot(lath.to, vec2(cos(turn), sin(turn))), dot(lath.to, vec2(-sin(turn), cos(turn))));
    float in01 = (1.0 - smoothstep(0.7, 1.0, max(abs(q.x) / 0.34, abs(q.y) / (0.09 + 0.10 * lath.id.x)))) * step(1.0 - uA.w, lath.id.y);
    c = mix(c, uTint[3] * (0.85 + 0.3 * lath.id.x), 0.9 * in01);
    h += 0.02 * in01;
  }
  if (uB.x > 0.0) {
    // Glass breaks in shells, with ripples around the blow.
    Cell shell = cells(p, ivec2(7), uSeed + 700u);
    float wave = sin(shell.d * 46.0 + 3.0 * mass) * exp(-2.0 * shell.d);
    float ridge = 1.0 - smoothstep(0.0, 0.05, shell.edge);
    h += uB.x * (1.6 * shell.d + 0.06 * wave + 1.2 * dot(shell.to, shell.id.xy - 0.5));
    c *= 1.0 + uB.x * (0.55 * (shell.id.z - 0.4) + 0.14 * wave + 0.65 * ridge);
  }
  h += 0.030 * fbm(uv, ivec2(95), 3, 0.65, uSeed + 760u) * dull;
  return vec4(c, h);
}
#endif

// Sediments. uA: size of the nodules, contrast, chips, gaps; uB: -, nodules, mud cracks, flutes of rain;
// uShare: -, -, weathering, joints. Their thickest beds are not painted here, where they would repeat at one
// pace and lie on level ground too: app.js draws those that the simulation laid down, on walls only.
#if KIND == 8
vec4 material(vec2 uv) {
  float bend = fbm(uv, ivec2(3), 6, 0.5, uSeed);
  float rough = fbm(uv, ivec2(12, 13), 6, 0.55, uSeed + 10u);
  float lumps = fbm(uv + 0.03 * bend, ivec2(5), 5, 0.5, uSeed + 15u);
  // Blocks between upright joints & partings that hardly leave the level; soft rocks crumble instead.
  float hard = uShare.w, thin = clamp(uA.x, 3.0, 20.0);
  Broken k = fracture(uv + vec2(0.0, 0.012 * bend), ivec2(max(3.0, thin * 0.35), thin), vec2(2.6, 2.0), vec2(0.95, 0.45), vec2(0.30, 0.18), 0.35 + 0.65 * hard, 0.2 + 0.8 * hard, uSeed + 400u);
  k.worn *= 0.25 + 0.75 * hard;
  float h = k.h * (0.25 + 0.75 * hard) + 0.35 * rough + 0.5 * lumps;
  vec3 c = patina(uv, k, uShare.z, uSeed + 420u) * (1.0 + 0.08 * uA.y * lumps);
  if (uA.z > 0.0) {
    // Small chips & flakes, in every direction
    float chip = smoothstep(-0.02, 0.05, fbm(uv, ivec2(34, 31), 4, 0.55, uSeed + 66u));
    c *= 1.0 + uA.z * 0.16 * (chip - 0.5);
    h += uA.z * 0.16 * chip;
  }
  if (uB.w > 0.0) {
    float carved = smoothstep(-0.30, 0.25, fbm(uv, ivec2(3), 4, 0.5, uSeed + 90u));
    float flutes = 1.0 - abs(noise(vec2(uv.x + 0.02 * bend, uv.y) * vec2(27.0, 3.0), ivec2(27, 3), uSeed + 95u)) * 1.6;
    float pits = smoothstep(0.26, 0.60, fbm(uv, ivec2(40, 32), 3, 0.6, uSeed + 97u));
    h += uB.w * (0.45 * (flutes - 0.8) * carved - 0.30 * pits);
    c *= 1.0 + uB.w * (0.12 * (flutes - 0.8) * carved - 0.26 * pits);
  }
  if (uB.y > 0.0) {
    // Nodules lying in rows
    Cell knot = cells(uv + vec2(0.0, 0.05 * bend / uA.x), ivec2(10, int(uA.x) * 5), uSeed + 110u);
    float size = 0.16 + 0.24 * knot.id.x, in01 = 1.0 - smoothstep(size - 0.05, size, knot.d + 0.12 * rough);
    in01 *= step(1.0 - uB.y, knot.id.y);
    c = mix(c, uTint[3] * (0.8 + 0.4 * knot.id.z), in01);
    h += 0.35 * in01 * (1.0 - knot.d);
  }
  if (uB.z > 0.0) {
    Cell mud = cells(uv + 0.012 * vec2(rough, bend), ivec2(17), uSeed + 180u), bit = cells(uv, ivec2(52), uSeed + 240u);
    float split = 1.0 - smoothstep(0.0, 0.10, mud.edge), hair = 1.0 - smoothstep(0.0, 0.09, bit.edge);
    h += uB.z * (0.20 * (mud.id.x - 0.5) - 0.45 * split - 0.15 * hair + 0.12 * (1.0 - bit.d));
    c *= 1.0 + uB.z * (0.16 * (mud.id.y - 0.5) - 0.48 * split - 0.20 * hair);
  }
  float grit = fbm(uv, ivec2(130), 3, 0.7, uSeed + 310u);
  h += 0.030 * grit;
  c *= 1.0 + 0.12 * grit;
  return vec4(c, h);
}
#endif

// Leaves & bands of rocks cooked & pressed. uA: bands across, contrast of the bands, folds, splitting into plates;
// uB: veins, eyes & garnets, polished scales, sugar grain; uShare.z: weathering
#if KIND == 9
vec4 material(vec2 uv) {
  vec2 bend = fbm2(uv, ivec2(3), 5, 0.5, uSeed);
  float swirl = fbm(uv + 0.10 * uA.z * bend, ivec2(4), 4, 0.5, uSeed + 12u);
  vec2 p = vec2(uv.x + 0.04 * bend.x, uv.y + uA.z * (0.22 * swirl + 0.03 * bend.y));
  float mass = fbm(uv + 0.05 * bend, ivec2(5), 6, 0.5, uSeed + 20u);
  // Long lenses that split along the leaves, broken across by joints,
  // which hardly follow the folds: rock breaks straight.
  Broken k = fracture(mix(uv, p, 0.35), ivec2(2, int(uA.x)), vec2(2.4, 2.0), vec2(0.9), vec2(0.26, 0.40), 0.45 + 0.55 * uA.w, 0.8, uSeed + 400u);
  float h = 1.3 * k.h + 0.35 * mass;
  vec3 c = patina(uv, k, uShare.z, uSeed + 420u);
  // Bands drawn out along the leaves, from a meter thick down to a centimeter
  float wide = fbm(p, ivec2(1, int(uA.x)), 3, 0.5, uSeed + 30u), thin = fbm(p, ivec2(2, int(uA.x) * 5), 4, 0.72, uSeed + 40u);
  float dark = smoothstep(-0.28, 0.28, 0.55 * wide + 0.75 * thin), pale = smoothstep(0.14, 0.36, thin - 0.3 * wide);
  c *= mix(vec3(1.0), mix(uTint[0], uTint[1], dark), uA.y);
  c = mix(c, c * uTint[2], pale * uA.y);
  h += uA.y * (0.20 * (0.5 - dark) + 0.10 * pale);
  if (uA.w > 0.0) {
    // Plates broken in steps, each with its own face
    float leaf = fbm(p, ivec2(4, 66), 4, 0.62, uSeed + 50u);
    float y = p.y * 23.0 + 0.8 * bend.x, row = floor(y);
    vec3 id = hash3(ivec2(int(floor(uv.x * 5.0 + 3.0 * hash3(ivec2(0, int(row)), ivec2(1, 23), uSeed + 59u).x)), int(row)), ivec2(5, 23), uSeed + 60u);
    float edge = 1.0 - smoothstep(0.0, 0.10, fract(y) + 0.10 * leaf);
    h += uA.w * (0.55 * (id.x - 0.5) + 0.16 * leaf + 0.35 * fract(y) - 0.25 * edge);
    c *= 1.0 + uA.w * (0.24 * (id.y - 0.5) + 0.26 * leaf - 0.22 * edge);
  }
  if (uB.z > 0.0) {
    Cell scale = cells(uv + 0.05 * bend, ivec2(9, 15), uSeed + 90u);
    float slick = fbm(uv + 0.05 * bend, ivec2(9, 40), 4, 0.6, uSeed + 150u);
    float edge = 1.0 - smoothstep(0.0, 0.07, scale.edge);
    c *= 1.0 + uB.z * (0.55 * (scale.id.x - 0.5) + 0.40 * slick - 0.38 * edge);
    c = mix(c, c * uTint[2], uB.z * step(0.7, scale.id.y));
    rough -= 0.22 * uB.z * step(0.5, scale.id.y) * (1.0 - edge);
    h += uB.z * (0.60 * (scale.id.z - 0.5) + 0.9 * dot(scale.to, scale.id.xy - 0.5) - 0.25 * edge);
  }
  if (uB.y > 0.0) {
    Cell eye = cells(p, ivec2(25, 44), uSeed + 200u);
    float size = 0.14 + 0.24 * eye.id.x, in01 = (1.0 - smoothstep(size - 0.06, size, eye.d)) * step(1.0 - uB.y, eye.id.y);
    c = mix(c, uTint[3] * (0.8 + 0.4 * eye.id.z), 0.9 * in01);
    h += 0.12 * in01;
  }
  if (uB.x > 0.0) {
    float a = fissure(fbm(uv + 0.05 * bend, ivec2(3, 4), 6, 0.5, uSeed + 270u), 0.022, fbm(uv, ivec2(3), 3, 0.5, uSeed + 277u) + 0.08);
    float b = fissure(fbm(uv + 0.05 * bend.yx, ivec2(7, 6), 6, 0.52, uSeed + 280u), 0.012, fbm(uv, ivec2(5), 3, 0.5, uSeed + 287u));
    c = mix(c, uTint[3], uB.x * max(a, 0.7 * b));
    rough = mix(rough, 0.55, uB.x * max(a, 0.7 * b));
    h += 0.10 * max(a, b) * uB.x;
  }
  float sugar = hash3(ivec2(uv * 512.0), ivec2(512), uSeed + 300u).x - 0.5;
  c *= 1.0 + 0.20 * uB.w * sugar;
  h += 0.030 * fbm(uv, ivec2(90), 3, 0.65, uSeed + 320u) + 0.008 * uB.w * sugar;
  return vec4(c, h);
}
#endif

// Pebbles, blocks & corals held in finer matter. uA: largest ones across, roundness, how many, how high they stand;
// uB: rows of beds, corals, weathering, share of mud
#if KIND == 10
vec4 material(vec2 uv) {
  float lumps = fbm(uv, ivec2(6), 7, 0.58, uSeed);
  float grit = fbm(uv, ivec2(120), 3, 0.7, uSeed + 10u);
  rough = 0.94;
  // What is bound together breaks like any rock; gravel does not.
  Broken k = fracture(uv, ivec2(3, 3), vec2(2.2), vec2(0.9), vec2(0.30), 0.4, 1.0, uSeed + 400u);
  if (uB.z < 0.5) k = Broken(0.0, 0.0, 0.0, vec3(0.5), vec3(0.5), 0.0);
  float h = 0.55 * lumps + 0.05 * grit;
  vec3 c = patina(uv, k, uB.z, uSeed + 420u) * uTint[0] * (1.0 + 0.20 * grit * (1.0 - uB.w));
  if (uB.x > 0.0) c *= 1.0 + 0.24 * uB.x * fbm(uv, ivec2(1, 7), 5, 0.55, uSeed + 14u) * 2.0;
  float taken = 0.0;
  for (int k = 0; k < 4; k++) {
    float grow = k == 0 ? 1.0 : (k == 1 ? 2.3 : (k == 2 ? 5.1 : 11.0));
    ivec2 per = ivec2(uA.x * grow, uA.x * grow * 1.25);
    Cell s = cells(uv + 0.05 / float(per.x) * vec2(lumps, grit), per, uSeed + 20u + uint(k) * 60u);
    float size = 0.20 + 0.28 * s.id.x, turn = s.id.y * 6.2831853, reach = 0.0;
    for (int j = 0; j < 5; j++) {
      float a = turn + float(j) * 1.2566 + 0.5 * sin(float(j) * 2.4 + s.id.x * 9.0);
      reach = max(reach, dot(s.to, vec2(cos(a), sin(a))));
    }
    float d = s.d + (1.0 - uA.y) * 0.75 * (reach * 1.12 - s.d);
    float in01 = (1.0 - smoothstep(size - 0.05, size, d)) * step(1.0 - uA.z, s.id.z) * step(taken, 0.5);
    float amp = uA.w * (k == 0 ? 0.40 : (k == 1 ? 0.24 : (k == 2 ? 0.12 : 0.06)));
    float dome = sqrt(max(1.0 - d * d / (size * size * 1.25), 0.0));
    vec3 stone = pick(fract(s.id.y * 7.31 + s.id.x)) * (0.86 + 0.28 * fract(s.id.x * 5.7)) * (1.0 + 0.16 * grit);
    if (uB.y > 0.0) {
      // Walls of a coral around its center
      float ray = 0.5 + 0.5 * cos(atan(s.to.y, s.to.x) * floor(9.0 + 9.0 * s.id.x)), ring = 0.5 + 0.5 * cos(s.d / size * (k == 0 ? 26.0 : 12.0));
      stone *= 1.0 - uB.y * 0.42 * mix(ring, ray, step(0.5, s.id.y));
      dome *= 1.0 - 0.25 * uB.y * mix(ring, ray, step(0.5, s.id.y));
    }
    // Dark contact at the foot of the stones
    c *= 1.0 - 0.30 * (1.0 - smoothstep(size, size + 0.14, d)) * step(1.0 - uA.z, s.id.z) * (1.0 - in01) * (1.0 - taken);
    h = mix(h, 0.40 * lumps + 2.2 * amp * dome, in01);
    c = mix(c, stone, in01);
    rough = mix(rough, 0.62 + 0.2 * s.id.y + 0.12 * (1.0 - uA.y), in01);
    taken = max(taken, in01);
  }
  return vec4(c * (1.0 - 0.45 * k.crack), h + k.h);
}
#endif

// Walls of 70 m & more. uA: slabs across & up, how broken they are, ledges; uB: caves, chimneys, how steep their
// faces are, open cracks; uShare.z: weathering
#if KIND == 11
vec4 material(vec2 uv) {
  vec2 bend = fbm2(uv, ivec2(3), 5, 0.45, uSeed);
  vec2 p = uv + 0.035 * bend;
  Broken k = fracture(p, ivec2(uA.xy), vec2(2.0, 2.6), vec2(0.95, uA.w > 3.0 ? 0.5 : 0.9), uB.z * vec2(1.0, 0.45), uA.z, uB.w, uSeed + 400u);
  float h = 1.2 * k.h + 0.7 * fbm(p, ivec2(4, 3), 5, 0.5, uSeed + 10u);
  float dark = 0.0, pale = 0.0;
  // Bands of the wall that stand back over ledges or hang out as roofs, along a part of it each
  if (uA.w > 0.0) {
    for (int j = 0; j < 2; j++) {
      int rows = int(uA.w) * (1 + j);
      float y = p.y * float(rows) + 0.16 * bend.y + 0.12 * noise(vec2(p.x * 9.0, p.y * float(rows)), ivec2(9, rows), uSeed + 20u + uint(j)), row = floor(y), f = y - row;
      vec3 r = hash3(ivec2(int(row), j), ivec2(rows, 2), uSeed + 25u);
      float along = smoothstep(-0.10, 0.12, noise(vec2(p.x * 3.0 + r.z * 3.0, row), ivec2(3, rows), uSeed + 27u + uint(j)) + 0.25);
      float out01 = r.x < 0.70 ? f : 1.0 - f, deep = (1.3 + 1.6 * r.y) * along * 4.0 / float(rows + 1);
      h += deep * (out01 - 0.5);
      pale = max(pale, along * (r.x < 0.70 ? smoothstep(0.93, 1.0, f) : 0.0));
      dark = max(dark, along * (r.x < 0.70 ? exp(-f * 14.0) * 0.35 : exp(-(1.0 - f) * 7.0) * 0.8));
    }
  }
  // Chimneys: a few deep clefts that zigzag up the wall & close
  for (int j = 0; j < 3; j++) {
    vec3 r = hash3(ivec2(j, 0), ivec2(3, 1), uSeed + 30u), s = hash3(ivec2(j, 1), ivec2(3, 2), uSeed + 31u);
    float t = fract(uv.y - r.y) / (0.45 + 0.50 * r.z);
    if (t > 1.0 || s.x > uB.y) continue;
    // Straight from one bend to the next, with a few sharp kinks in between
    float zig = 0.0;
    for (int o = 1; o <= 2; o++) {
      int bends = 3 + 10 * (o - 1);
      float at = uv.y * float(bends), low = floor(at);
      zig += (mix(hash3(ivec2(int(low), j), ivec2(bends, 3), uSeed + 33u).x, hash3(ivec2(int(low) + 1, j), ivec2(bends, 3), uSeed + 33u).x, at - low) - 0.5) * 0.12 / float(o * o);
    }
    float d = fract(uv.x - r.x - zig + 0.5) - 0.5, wide = (0.012 + 0.040 * s.y) * sqrt(max(4.0 * t * (1.0 - t), 0.0)) + 1e-4;
    // One side steeper than the other
    float cleft = max(1.0 - abs(d) / (wide * (d * (s.z - 0.5) > 0.0 ? 1.8 : 0.8)), 0.0);
    h -= cleft * wide * 18.0;
    dark = max(dark, 0.45 * smoothstep(0.15, 0.95, cleft));
  }
  vec3 c = patina(p, k, uShare.z, uSeed + 420u);
  if (uB.x > 0.0) {
    // Hollows eaten by the water, gathered here & there along the beds
    float hole = fbm(uv + 0.01 * bend, ivec2(13, 17), 4, 0.5, uSeed + 50u) + 0.45 * fbm(uv, ivec2(3, 5), 2, 0.5, uSeed + 55u) ;
    float in01 = smoothstep(0.30, 0.42, hole) * uB.x;
    h -= 1.3 * in01;
    dark = max(dark, 0.70 * in01);
  }
  float grit = fbm(uv, ivec2(60), 4, 0.6, uSeed + 70u);
  h += 0.07 * grit;
  c *= (1.0 + 0.10 * grit + 0.15 * pale) * (1.0 - 0.38 * dark);
  return vec4(c, h);
}
#endif

// Lava flows one over the other, each split into prisms below & rubble on top. uA: prisms across, flows
#if KIND == 12
vec4 material(vec2 uv) {
  vec2 bend = fbm2(uv, ivec2(3, 2), 5, 0.45, uSeed);
  int flows = int(uA.y), across = int(uA.x);
  float y = uv.y * uA.y + 0.22 * bend.y, row = floor(y), f = y - row;
  vec3 r = hash3(ivec2(0, int(row)), ivec2(1, flows), uSeed + 10u);
  Broken k = fracture(uv + 0.02 * bend, ivec2(5, 5), vec2(2.4), vec2(0.95), vec2(0.45), 1.0, 1.0, uSeed + 400u);
  float top = 0.50 + 0.30 * r.y + 0.10 * noise(vec2(uv.x * 7.0, row), ivec2(7, flows), uSeed + 12u); // share of the prisms
  vec3 c = patina(uv, k, uShare.z, uSeed + 420u);
  float h = 0.7 * k.h;
  if (f < top) {
    // Prisms lean & fan out
    vec2 q = vec2(uv.x * uA.x + (f - 0.5) * 3.0 * noise(vec2(uv.x * 3.0, row), ivec2(3, flows), uSeed + 14u) + 0.6 * bend.x, row);
    float first = floor(q.x), best = 9.0, col = 0.0, wide = 1.0;
    for (int i = -1; i <= 1; i++) {
      float at = first + float(i), e = at + 0.6 * hash3(ivec2(int(at), int(row)), ivec2(across, flows), uSeed + 16u).x;
      if (q.x >= e) { col = at; best = q.x - e; wide = at + 1.0 + 0.6 * hash3(ivec2(int(at) + 1, int(row)), ivec2(across, flows), uSeed + 16u).x - e; }
    }
    vec3 id = hash3(ivec2(int(col), int(row)), ivec2(across, flows), uSeed + 18u);
    // Neighbors fall together, in bundles.
    float bundle = hash3(ivec2(int(floor(col / 4.0 + 0.3 * id.x)), int(row)), ivec2(across / 4, flows), uSeed + 19u).x;
    float t = best / wide, turn = 0.25 + 0.5 * id.x, sides = t < turn ? t / turn : (1.0 - t) / (1.0 - turn), broken = step(top * (0.45 + 0.55 * bundle + 0.12 * id.y), f);
    float joint = 1.0 - smoothstep(0.0, 0.16, min(t, 1.0 - t) * wide);
    h = 0.25 * k.h + 0.55 * wide * min(sides, 0.8) + 0.5 * (id.z - 0.5) + 1.2 * (bundle - 0.5) - 1.3 * broken - 0.30 * joint;
    c = mix(vec3(1.0), c, 0.6) * (0.84 + 0.32 * id.y) * (1.0 - 0.35 * joint) * (1.0 - 0.12 * broken);
  } else {
    h += 0.9;
  }
  // Red baked ground between two flows, in the shade of the upper one
  float baked = 1.0 - smoothstep(0.02, 0.07, f + 0.04 * k.block.x);
  h += 1.6 * f - 1.4 * baked;
  c = mix(c, vec3(0.92, 0.62, 0.50), 0.7 * baked) * (1.0 - 0.45 * baked);
  float grit = fbm(uv, ivec2(70), 4, 0.6, uSeed + 70u);
  return vec4(c * (1.0 + 0.12 * grit), h + 0.06 * grit);
}
#endif

void main() {
#if KIND >= 6
  rough = uRough;
#endif
  vec4 m = material(gl_FragCoord.xy / uRes);
#if KIND >= 6
  m.a = 0.5 + 0.16 * m.a;
#endif
  outColor = vec4(m.rgb * 0.5, m.a);
  float h = clamp(m.a * 0.5 + 0.25, 0.0, 0.999999);
  vec3 parts = fract(h * vec3(1.0, 255.0, 65025.0));
  outHeight = vec4(parts - parts.yzz * vec3(1.0 / 255.0, 1.0 / 255.0, 0.0), clamp(rough, 0.0, 1.0));
}`;

const MATERIAL_SHAPE_FS = `#version 300 es
precision highp float;
uniform highp sampler2D uHeight;
uniform float uRock; // 1 for broken rock, whose heights are true to scale
out vec4 outColor;
float high(ivec2 p) {
  vec3 c = texelFetch(uHeight, p & (textureSize(uHeight, 0) - 1), 0).rgb;
  return (dot(c, vec3(1.0, 1.0 / 255.0, 1.0 / 65025.0)) - 0.25) * 2.0;
}
void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  float h = high(p), dull = pow(texelFetch(uHeight, p, 0).a, 4.0), size = float(textureSize(uHeight, 0).x);
  vec2 slope = vec2(high(p + ivec2(1, 0)) - high(p - ivec2(1, 0)), high(p + ivec2(0, 1)) - high(p - ivec2(0, 1))) * size / 1024.0;
  // Hollows see less of the sky than what stands around them.
  float around = 0.0;
  for (int k = 0; k < 12; k++) {
    float a = float(k) * 0.5235988;
    around += high(p + ivec2(vec2(cos(a), sin(a)) * (k % 2 == 0 ? 7.0 : 16.0) * size / 1024.0));
  }
  float hollow = max(around / 12.0 - h, 0.0);
  if (uRock < 0.5) {
    slope *= 6.0;
    float upright = 1.0 / sqrt(1.0 + dot(slope, slope));
    outColor = vec4(slope * upright * 0.5 + 0.5, clamp(1.0 - 2.6 * hollow, 0.0, 1.0), 0.5 * (dull + 1.0 - upright * upright));
    return;
  }
  // A height of 0.16 is a 25th of the width.
  const float DEEP = 1024.0 / 25.0 / 0.16;
  slope *= DEEP * 0.5;
  // What hangs over a point keeps the light of the sky & sun away.
  float shade = 0.0;
  for (int k = 0; k < 8; k++) {
    float t = float(2 + k * (k + 1));
    for (int side = -1; side <= 1; side++) {
      float over = (high(p + ivec2(vec2(float(side) * 0.6, 1.0) * t * size / 1024.0)) - h) * DEEP;
      shade += clamp((over - 0.7 * t) / (0.6 * t + 2.0), 0.0, 1.0) * (side == 0 ? 0.12 : 0.06);
    }
  }
  float sky = (1.0 - 0.75 * min(shade, 1.0)) * clamp(1.0 - 3.5 * hollow, 0.35, 1.0);
  float upright = 1.0 / sqrt(1.0 + dot(slope, slope));
  outColor = vec4(slope * upright * 0.5 + 0.5, sky, 0.5 * (dull + 1.0 - upright * upright));
}`;

// Returns { color, shape, mean, dull }: two texture arrays, and for each layer its mean color (3 floats),
// its mean dullness & share of the sky (2 floats).
function paintMaterials(gl, aniso) {
  // ~570 MB in full: too much for the shared memory of small graphics chips
  const info = gl.getExtension("WEBGL_debug_renderer_info");
  const card = String(info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER));
  const res = /intel|swiftshader|llvmpipe|basic render|mali|adreno|radeon\(tm\) graphics/i.test(card) ? MATERIAL_RES / 2 : MATERIAL_RES;
  const link = (fs) => {
    const program = gl.createProgram();
    for (const [type, src] of [[gl.VERTEX_SHADER, MATERIAL_VS], [gl.FRAGMENT_SHADER, fs]]) {
      const shader = gl.createShader(type);
      gl.shaderSource(shader, src);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    return program;
  };
  const use = (program) => {
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(gl.getAttachedShaders(program).map((x) => gl.getShaderInfoLog(x)).join("\n") + gl.getProgramInfoLog(program));
    }
    gl.useProgram(program);
  };
  // All are sent to the compiler before any is needed: it works on several at once.
  const painters = {};
  for (const { kind } of MATERIALS) painters[kind] ??= link(`#version 300 es\n#define KIND ${kind}\n${MATERIAL_FS}`);
  const shaper = link(MATERIAL_SHAPE_FS);

  const vao = gl.createVertexArray();
  gl.bindVertexArray(vao);
  const [frame, mold] = [gl.createFramebuffer(), gl.createFramebuffer()];
  gl.disable(gl.DEPTH_TEST);
  gl.disable(gl.CULL_FACE);
  gl.disable(gl.BLEND);
  gl.viewport(0, 0, res, res);
  gl.activeTexture(gl.TEXTURE0);
  const levels = Math.log2(res) + 1;
  const [color, shape] = [0, 1].map(() => {
    const tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, tex);
    gl.texStorage3D(gl.TEXTURE_2D_ARRAY, levels, gl.RGBA8, res, res, MATERIAL_COUNT);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    if (aniso) gl.texParameterf(gl.TEXTURE_2D_ARRAY, aniso.TEXTURE_MAX_ANISOTROPY_EXT, 8);
    return tex;
  });
  const height = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, height);
  gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, res, res);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
  gl.bindFramebuffer(gl.FRAMEBUFFER, mold);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT1, gl.TEXTURE_2D, height, 0);
  gl.drawBuffers([gl.COLOR_ATTACHMENT0, gl.COLOR_ATTACHMENT1]);
  for (let k = 0; k < MATERIAL_COUNT; k++) {
    gl.bindFramebuffer(gl.FRAMEBUFFER, mold);
    gl.framebufferTextureLayer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, color, 0, k);
    const { kind, a, b, share, tint } = MATERIALS[k];
    const painter = painters[kind], at = (name) => gl.getUniformLocation(painter, name);
    use(painter);
    gl.uniform1f(at("uRes"), res);
    if (kind >= 6) {
      gl.uniform1ui(at("uSeed"), 1000 * (k + 1));
      gl.uniform1f(at("uRough"), ROUGHNESS[k] ?? 0.86);
      gl.uniform4fv(at("uA"), a);
      gl.uniform4fv(at("uB"), b);
      gl.uniform4fv(at("uShare"), share || [0, 0, 0, 0]);
      gl.uniform3fv(at("uTint"), tint.flat());
    }
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.bindFramebuffer(gl.FRAMEBUFFER, frame);
    gl.framebufferTextureLayer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, shape, 0, k);
    use(shaper);
    gl.uniform1f(gl.getUniformLocation(shaper, "uRock"), kind >= 6 ? 1 : 0);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }
  for (const tex of [color, shape]) {
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, tex);
    gl.generateMipmap(gl.TEXTURE_2D_ARRAY);
  }
  // The last mipmap holds the mean: dividing by it leaves the color of the place unchanged from afar.
  const mean = new Float32Array(MATERIAL_COUNT * 3), dull = new Float32Array(MATERIAL_COUNT * 2);
  const pixel = new Uint8Array(4);
  for (let k = 0; k < MATERIAL_COUNT; k++) {
    gl.framebufferTextureLayer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, color, levels - 1, k);
    gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
    for (let c = 0; c < 3; c++) mean[k * 3 + c] = Math.max(pixel[c], 1) / 255;
    gl.framebufferTextureLayer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, shape, levels - 1, k);
    gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
    dull[k * 2] = (2 * pixel[3]) / 255;
    dull[k * 2 + 1] = Math.max(pixel[2], 1) / 255;
  }
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  gl.bindVertexArray(null);
  gl.deleteFramebuffer(frame);
  gl.deleteFramebuffer(mold);
  gl.deleteTexture(height);
  gl.deleteVertexArray(vao);
  for (const program of [...Object.values(painters), shaper]) gl.deleteProgram(program);
  return { color, shape, mean, dull };
}
