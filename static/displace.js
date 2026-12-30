// WorldForge — relief finer than the heights sent by the server: rocks really stand out of the ground.
//
// The textures of materials.js know how high each of their points stands. This height is used three times:
// - `lift`: each tile keeps a small map of how far its vertices move along the slope of the ground, painted once;
// - around the camera, squares of finer & finer triangles take over, with a map ten times sharper;
// - what is finer than the triangles is found by the shader of the ground, which follows each line of sight down
//   into the texture (`sinkIn`).
// Whoever draws the ground with VS_SRC, for shadows or else, sets the uniforms of a tile, then calls `lifts.draw`.

const TILE_LAST = 128; // quads per side of a tile
const LIFT_LEVEL = 12; // first level whose vertices are close enough to show rocks
const FINE_SLOTS = 9; // tiles around the camera with a sharp map
const FINE_DEPTH = 3; // times that squares are halved below the vertices of a tile
const FINE_QUADS = 32; // quads per side of a square
const FINE_REACH = 133; // triangles are used up to so many times their side
const LIFT_UNITS = [16, 17, 18]; // texture units: map of the tile, sharp map, heights
const STITCH = 40; // vertices over which a tile eases to the coarser one next to it, see stitchedHeights

// Value noise on a lattice
const GROUND_NOISE = `
float hash21(uvec2 p) {
  uint h = p.x * 0x9E3779B1u ^ p.y * 0x85EBCA6Bu;
  h = (h ^ (h >> 15)) * 0x2C1B3C6Du;
  h = (h ^ (h >> 12)) * 0x297A2D39u;
  return float((h ^ (h >> 15)) >> 8) * (1.0 / 16777216.0);
}

float softNoise(vec2 p) {
  vec2 c = floor(p), f = p - c;
  uvec2 i = uvec2(ivec2(c) + 65536);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash21(i), hash21(i + uvec2(1u, 0u)), f.x), mix(hash21(i + uvec2(0u, 1u)), hash21(i + 1u), f.x), f.y);
}
`;

// Derivatives of the unnormalized cube position along u and v
const CUBE_AXES = `
vec3 cubeAxisU(int face) {
  if (face == 0) return vec3(0.0, 0.0, -1.0);
  if (face == 1) return vec3(0.0, 0.0, 1.0);
  return vec3(face == 5 ? -1.0 : 1.0, 0.0, 0.0);
}

vec3 cubeAxisV(int face) {
  if (face == 2) return vec3(0.0, 0.0, -1.0);
  if (face == 3) return vec3(0.0, 0.0, 1.0);
  return vec3(0.0, 1.0, 0.0);
}
`;

// For the vertices of the ground
const LIFT_GLSL = `
uniform float uLifted; // 0 without a map, 1 with that of the tile, 2 with the sharp one too
uniform highp sampler2D uLift; // displacement along u, v & upwards (m), and the part due to the closest texture
uniform highp sampler2D uLiftFine;
uniform highp sampler2D uGround; // height, slopes & level of the beds at the vertices of the tile
uniform float uMetre;
uniform vec2 uSpacing; // distance between two vertices of the tile: m, then share of its side

// The ground between the vertices, on the very triangles that are drawn further away
vec4 groundAt(vec2 uv) {
  vec2 p = uv / uSpacing.y, c = min(floor(p), 1.0 / uSpacing.y - 1.0), f = p - c;
  ivec2 i = ivec2(c);
  vec4 a = texelFetch(uGround, i, 0), d = texelFetch(uGround, i + 1, 0);
  if (f.x > f.y) {
    vec4 b = texelFetch(uGround, i + ivec2(1, 0), 0);
    return a + (b - a) * f.x + (d - b) * f.y;
  }
  vec4 b = texelFetch(uGround, i + ivec2(0, 1), 0);
  return a + (d - b) * f.x + (b - a) * f.y;
}
// The same without its creases, for the closest triangles: a curve through the vertices (Catmull-Rom)
vec4 roundAt(vec2 uv) {
  float last = 1.0 / uSpacing.y;
  vec2 p = uv * last, c = min(floor(p), last - 1.0), f = p - c;
  vec4 all = vec4(0.0);
  vec4 wx = vec4(((2.0 - f.x) * f.x - 1.0) * f.x, (3.0 * f.x - 5.0) * f.x * f.x + 2.0, ((4.0 - 3.0 * f.x) * f.x + 1.0) * f.x, (f.x - 1.0) * f.x * f.x) * 0.5;
  vec4 wy = vec4(((2.0 - f.y) * f.y - 1.0) * f.y, (3.0 * f.y - 5.0) * f.y * f.y + 2.0, ((4.0 - 3.0 * f.y) * f.y + 1.0) * f.y, (f.y - 1.0) * f.y * f.y) * 0.5;
  for (int k = 0; k < 16; k++) all += texelFetch(uGround, ivec2(clamp(c + vec2(k & 3, k >> 2) - 1.0, 0.0, last)), 0) * wx[k & 3] * wy[k >> 2];
  return all;
}
float sharpAt(float metres) { return uLifted < 1.5 ? 0.0 : 1.0 - smoothstep(0.6, 1.0, metres / (${FINE_REACH}.0 * 0.5 * uSpacing.x)); }
vec4 liftAt(vec2 uv, float metres) {
  vec4 lift = textureLod(uLift, (uv + 0.5 * uSpacing.y) / (1.0 + uSpacing.y), 0.0);
  float sharp = sharpAt(metres);
  if (sharp <= 0.0) return lift;
  float side = float(textureSize(uLiftFine, 0).x), texel = uSpacing.x / uSpacing.y / side;
  return mix(lift, textureLod(uLiftFine, (uv * (side - 1.0) + 0.5) / side, log2(max(metres / (${FINE_REACH}.0 * texel), 1.0))), sharp);
}
`;

// For the pixels: heights of the textures, laid in patches as `lay` of FS_SRC lays their colors
const HIGH_GLSL = `
float meanHigh(float layer) { return textureLod(uMatColor, vec3(0.5, 0.5, layer), 20.0).a; }
float laidHigh(float layer, vec2 q, uint last, bool rock, float lod) {
  vec2 s = vec2(q.x + 0.5 * q.y, q.y), i = floor(s), f = s - i;
  float under = step(f.x + f.y, 1.0);
  vec3 w = under > 0.5 ? vec3(1.0 - f.x - f.y, f.y, f.x) : vec3(f.x + f.y - 1.0, 1.0 - f.x, 1.0 - f.y);
  w = w * w;
  w = w * w * w;
  w = max(w / (w.x + w.y + w.z) - 0.10, 0.0);
  float high = 0.0, total = 0.0;
  for (int k = 0; k < 3; k++) {
    if (w[k] <= 0.0) continue;
    uvec2 at = uvec2(ivec2(i + (under > 0.5 ? vec2(k == 2, k == 1) : vec2(k != 1, k != 2)))) & last;
    vec2 shift = vec2(hash21(at), hash21(at + 977u)), p = q;
    if (rock) p.x *= shift.x > 0.5 ? -1.0 : 1.0;
    else {
      float a = 6.2832 * (shift.x - 0.5);
      p = mat2(cos(a), sin(a), -sin(a), cos(a)) * q;
    }
    float a = textureLod(uMatColor, vec3(p + shift * 7.0, layer), lod).a;
    float share = w[k] * (0.05 + a * a);
    high += a * share;
    total += share;
  }
  return high / total;
}
// Texels of a texture of the materials under a pixel, whose sides in the texture are qx & qy
float lodOf(vec2 qx, vec2 qy) {
  float a = length(qx), b = length(qy);
  return log2(max(max(min(a, b), max(a, b) / 6.0) * float(textureSize(uMatColor, 0).x), 1.0));
}
// Metres that stand for a height of 1 in the closest texture, "width" metres wide
float tallOf(bool rock, bool loose, float width) { return width * (rock || loose ? 0.25 : 0.02); }
`;

// Relief finer than the mesh. "shift" is to be added to vDetail (xy) & to the height along the beds, in cells (z);
// "sun" is the share of its light that the same relief lets through.
const SINK_GLSL = `
uniform float uReliefScale;
uniform float uDeep; // how much of it is worked out: 0 for none
uniform float uMetre;
uniform vec3 uMesh; // sides of the triangles: distance they are used up to over it, finest & largest (m)
struct Sunk { vec3 shift; float sun; };

vec2 sinkPlane(vec3 c, int k) { return k == 0 ? c.yz : (k == 1 ? c.xz : c.xy); }

// Soils are given by "soil", -1 for those without relief. "at" is the point in cells, "fine" the same
// counted from closer, "atX" & "atY" its derivatives; "beyond" tells how near another rock is, up to a half.
Sunk sinkIn(int kind, int soil, vec3 side, float bare, float beyond, vec3 n, vec3 up, vec3 V, vec3 L, vec3 at, vec2 fine, vec3 atX, vec3 atY) {
  Sunk s = Sunk(vec3(0.0), 1.0);
  bool rock = bare > 0.5;
  int k = !rock || (side.z > side.x && side.z > side.y) ? 2 : (side.x > side.y ? 0 : 1);
  float metres = length(vRelPos) / uMetre, facing = dot(V, n);
  float seen = uDeep * (1.0 - smoothstep(rock ? 90.0 : 25.0, rock ? 160.0 : 60.0, metres)) * smoothstep(0.06, 0.30, facing);
  // The sides of blocks are left to the mesh.
  seen *= 1.0 - smoothstep(0.5, 1.1, vLift.y);
  // Neither between two projections nor between rock & soil would the textures agree.
  seen *= smoothstep(0.0, 0.08, abs(bare - 0.5)) * (rock ? smoothstep(0.42, 0.65, side[k]) * (1.0 - smoothstep(0.25, 0.45, beyond)) : float(soil >= 0));
  if (seen <= 0.0) return s;
  if (rock && k == 2 && uMatLarge[kind] == 55) kind = 7; // as in matter()
  float layer = float(rock ? kind : soil), scale = uMatScale.x;
  uint last = uint(4.0 * scale) - 1u;
  float tall = tallOf(rock, isLoose(soil), uCellM / scale), mean = meanHigh(layer);

  // Cells crossed by a metre along each axis of space
  float aa = dot(vFlatU, vFlatU), bb = dot(vFlatV, vFlatV), ab = dot(vFlatU, vFlatV), toCells = 32768.0 * uMetre / (aa * bb - ab * ab);
  mat3 cells = transpose(mat3((vFlatU * bb - vFlatV * ab) * toCells, (vFlatV * aa - vFlatU * ab) * toCells, up * (uPerMetre * uMetre * 8000.0 / 0.034 / uReliefScale)));

  vec3 along = cells * (n * facing - V);
  vec2 q = sinkPlane(vec3(fine, at.z), k) * scale, dq = sinkPlane(along, k) * scale;
  float lod = lodOf(sinkPlane(atX, k) * scale, sinkPlane(atY, k) * scale);
  // The mesh follows the texture as closely as its triangles allow: the surface is not far from it.
  float spacing = clamp(metres / uMesh.x, uMesh.y, uMesh.z), low = rock || isLoose(soil) ? vLift.x : 0.0;
  float room = min(0.40 * tall, 0.08 * tall + 0.45 * spacing);
  int steps = int(mix(15.0, 6.0, facing) * uDeep);
  float dt = 2.2 * room / facing / float(steps), t = -room / facing, before = 0.0, gap = 0.0;
  float coarse = max(lod, log2(max(dt * length(dq) * float(textureSize(uMatColor, 0).x), 1.0)) - 2.0);
  for (int i = 0; i <= steps; i++) {
    gap = low - t * facing - tall * (laidHigh(layer, q + dq * t, last, rock, coarse) - mean);
    if (gap < 0.0) break;
    before = gap;
    t += dt;
  }
  if (gap < 0.0 && t > -room / facing) {
    // Between the last two steps, closer & closer
    float from = t - dt, to = t;
    for (int i = 0; i < 3; i++) {
      t = mix(from, to, clamp(before / (before - gap), 0.1, 0.9));
      float here = low - t * facing - tall * (laidHigh(layer, q + dq * t, last, rock, max(lod, coarse - 1.0 - float(i))) - mean);
      if (here < 0.0) { to = t; gap = here; } else { from = t; before = here; }
    }
  }
  t *= seen;
  s.shift = along * t;

  float rise = dot(L, n);
  if (rise > 0.0) {
    q += dq * t;
    vec2 dl = sinkPlane(cells * (L - n * rise), k) * scale;
    // On the side of a block, the height of the texture jumps from one pixel to the next: that of the line of sight does not.
    float high = tall * mean + max(low - t * facing, tall * (laidHigh(layer, q, last, rock, lod) - mean)), reach = min(0.35 * tall / max(rise, 0.1), 3.0), hidden = 0.0;
    for (int i = 0; i < 5; i++) {
      float l = reach * pow((float(i) + 0.6) / 5.0, 1.6);
      float over = tall * laidHigh(layer, q + dl * l, last, rock, max(lod, log2(max(l * 0.12 * length(dl) * float(textureSize(uMatColor, 0).x), 1.0)))) - high - rise * l;
      hidden = max(hidden, over / (0.02 * tall + 0.22 * l));
    }
    s.sun = 1.0 - clamp(hidden, 0.0, 1.0) * seen;
  }
  return s;
}
`;

// ---------------- Maps ----------------
const LIFT_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec2 aGridUV;
layout(location = 2) in vec3 aRelief;
layout(location = 3) in float aTop;
uniform vec3 uCenter;
uniform int uFace;
uniform vec2 uOrigin;
uniform float uStep;
uniform float uReliefScale;
uniform vec2 uDetail;
uniform float uSide; // pixels of the map
out vec2 vUV;
out vec2 vDetail;
out vec3 vUp;
out vec3 vFlatU;
out vec3 vFlatV;
out vec3 vSlope;
out float vHeight;
out float vTop;
${CUBE_AXES}
void main() {
  vec2 at = uOrigin + aGridUV * uStep;
  vec3 axU = cubeAxisU(uFace), axV = cubeAxisV(uFace);
  vec2 mid = uOrigin + 0.5 * uStep;
  vUp = normalize(uCenter + (axU * (at.x - mid.x) + axV * (at.y - mid.y)) / sqrt(1.0 + dot(mid, mid)));
  float flat_ = 1.0 / sqrt(1.0 + dot(at, at));
  vFlatU = (axU - vUp * dot(axU, vUp)) * flat_;
  vFlatV = (axV - vUp * dot(axV, vUp)) * flat_;
  vUV = aGridUV;
  vDetail = uDetail + aGridUV * (uStep * 32768.0);
  vHeight = aRelief.x;
  vSlope = vec3(aRelief.yz * uReliefScale, 0.0);
  vTop = aTop;
  // The first & last pixels lie right on the sides of the tile.
  gl_Position = vec4((aGridUV * (uSide - 1.0) + 0.5) / uSide * 2.0 - 1.0, 0.0, 1.0);
}`;

const LIFT_FS = `#version 300 es
precision highp float;
precision highp sampler2DArray;
precision highp usampler2D;
in vec2 vUV;
in vec2 vDetail;
in vec3 vUp;
in vec3 vFlatU;
in vec3 vFlatV;
in vec3 vSlope;
in float vHeight;
in float vTop;
uniform sampler2D uTex, uRocks, uLight, uShore;
uniform usampler2D uKinds;
uniform sampler2DArray uMatColor;
uniform int uMatLarge[${MATERIAL_COUNT}];
uniform vec3 uMatScale;
uniform float uPerMetre, uCellM, uSteep;
uniform vec2 uDetail;
uniform vec2 uOrigin;
uniform float uStep;
uniform vec4 uRises; // levels lost on the other side of each side of the tile (left, right, low, high)
out vec4 outLift;
${GROUND_NOISE}${HIGH_GLSL}
bool isLoose(int kind) { return kind == 43 || kind == 45 || kind == 46; }
// Sharp steps, which would stretch the colors, are eased over at least 2 ^ "least" texels.
float reachOf(float repeats, float least) { return max(log2(repeats * float(textureSize(uMatColor, 0).x)), least); }
vec2 slopeAt(float lod) {
  vec2 e = (textureLod(uLight, (vUV * 255.0 + 0.5) / 256.0, lod).xy * 255.0 - 127.0) / 127.0;
  return e / sqrt(max(1.0 - dot(e, e), 0.02));
}
vec3 facing(vec3 u, vec3 v) {
  vec3 n = normalize(cross(u, v));
  return dot(n, vUp) < 0.0 ? -n : n;
}
void main() {
  vec3 up = normalize(vUp);
  float metres = vHeight * 8000.0 / 0.034;
  // On the sides of the tile, only what the neighbor knows too: vertices must move alike.
  vec2 side = min(vUV, 1.0 - vUV) * 24.0;
  float inside = smoothstep(0.0, 1.0, min(side.x, side.y));
  vec2 slope = mix(slopeAt(0.0), slopeAt(2.5), inside);
  float rise = uSteep * 0.7854;
  vec3 n = facing(vFlatU + up * slope.x * rise, vFlatV + up * slope.y * rise);
  vec3 wide = normalize(mix(n, facing(vFlatU + up * vSlope.x, vFlatV + up * vSlope.y), inside));

  // As in the shader of the ground: which rock lies there, and how much of it shows
  float steep = 1.0 - clamp(dot(wide, up), 0.0, 1.0), wall = smoothstep(0.22, 0.45, steep);
  vec2 from = clamp(vUV + wall * 4.0 / 256.0 * vSlope.xy / max(length(vSlope.xy), 1e-4) * inside, 0.002, 0.998);
  vec3 albedo = texture(uTex, from).rgb;
  vec4 rockHere = texture(uRocks, from);
  float bare = max(rockHere.a, smoothstep(0.32, 0.55, steep) * step(0.004, rockHere.r) * step(0.0, vHeight));
  vec2 at = vDetail * uMatScale.y * 2.5;
  vec2 stray = vec2(softNoise(at) + 0.5 * softNoise(at * 4.7), softNoise(at + 37.0) + 0.5 * softNoise(at * 4.7 + 37.0)) - 0.75;
  vec2 cells = vec2(textureSize(uKinds, 0)), corner = clamp(from + stray * inside * 3.0 / 256.0, 0.0, 0.9999) * cells - 0.5, part = fract(corner);
  int kind = 0, other = -1;
  float ours = 0.0, theirs = 0.0;
  for (int k = 0; k < 4; k++) {
    ivec2 to = ivec2(k & 1, k >> 1);
    int next = int(texelFetch(uKinds, clamp(ivec2(floor(corner)) + to, ivec2(0), ivec2(cells) - 1), 0).r);
    if (isLoose(next) && wall > 0.3) next = 36;
    float w = abs(1.0 - float(to.x) - part.x) * abs(1.0 - float(to.y) - part.y);
    if (k == 0 || next == kind) { kind = next; ours += w; }
    else if (other < 0 || next == other) { other = next; theirs += w; }
  }
  if (theirs > ours) kind = other;
  bool loose = isLoose(kind);

  vec3 alongU = normalize(vFlatU), alongV = normalize(vFlatV);
  vec3 share = pow(vec3(abs(dot(wide, alongU)), abs(dot(wide, alongV)), abs(dot(wide, up)) * 0.85), vec3(5.0));
  share = max(share / (share.x + share.y + share.z) - 0.10, 0.0);
  share /= share.x + share.y + share.z;
  float width = uCellM / uMatScale.x, level = (metres - vTop) * uPerMetre;
  // Next to coarser tiles, no more details than theirs
  vec4 near = 1.0 - clamp(vec4(vUV.x, 1.0 - vUV.x, vUV.y, 1.0 - vUV.y) * ${TILE_LAST}.0 / ${STITCH}.0, 0.0, 1.0);
  vec4 blur = uRises * near * near * (3.0 - 2.0 * near);
  float ease = exp2(max(max(blur.x, blur.y), max(blur.z, blur.w)));
  vec2 fine = mod(uDetail, 16.0) + vUV * (uStep * 32768.0);
  uvec2 last = uvec2(4.0 * uMatScale.x, 256.0 * uMatScale.y) - 1u;
  vec3 here = vec3(vDetail, level);
  // Cells between two vertices, along the slope: vertices far apart on a wall only follow what is as wide.
  float reach = length(dFdx(vDetail)) * ease * max(1.0, length(slope) * 0.7854 * uPerMetre * uCellM);
  vec2 rock = vec2(0.0);
  for (int k = 0; k < 3; k++) {
    if (share[k] <= 0.0 || bare < 0.004) continue;
    vec2 q = k == 0 ? here.yz : (k == 1 ? here.xz : here.xy);
    vec2 close_ = k == 0 ? vec2(fine.y, level) : (k == 1 ? vec2(fine.x, level) : fine);
    float large = float(uMatLarge[kind]), layer = float(k == 2 && large == 55.0 ? 7 : kind);
    if (k == 2 && large >= 52.0) large = 53.0;
    mat2 mid = (k == 2 ? mat2(2.0, 1.0, -1.0, 2.0) * 0.5 : mat2(1.0)) * uMatScale.y;
    float a = laidHigh(layer, close_ * uMatScale.x, last.x, true, reachOf(reach * uMatScale.x, 3.0)) - meanHigh(layer);
    float b = laidHigh(large, mid * q + vec2(0.37, 0.61), last.y, true, reachOf(reach * uMatScale.y, 4.5)) - meanHigh(large);
    rock += share[k] * vec2(a * tallOf(true, false, width), b * 8.0 * width * 0.25 * 0.7);
  }
  float green = smoothstep(-0.01, 0.05, albedo.g - max(albedo.r, albedo.b));
  float gravel = loose ? (laidHigh(float(kind), fine * uMatScale.x, last.x, false, reachOf(reach * uMatScale.x, 3.0)) - meanHigh(float(kind))) * tallOf(false, true, width) * (1.0 - green) : 0.0;
  vec2 lift = mix(vec2(gravel, 0.0), rock, bare);

  // Neither lakes nor the bottom of the sea move, and dry ground never sinks under the sea.
  float wet = smoothstep(0.2, 0.6, texture(uShore, (vUV * 255.0 + 0.5) / 256.0).r) * (1.0 - smoothstep(0.10, 0.30, steep));
  lift *= (1.0 - wet) * smoothstep(-6.0, 0.0, metres);
  // Two faces of the cube know nothing of each other's textures.
  vec2 border = (1.0 - abs(uOrigin + vUV * uStep)) * 32768.0 * uCellM;
  lift *= smoothstep(0.0, 10.0, min(border.x, border.y));
  float drawn = metres * uSteep, all = lift.x + lift.y;
  if (metres > 0.0) all = max(all, -0.85 * drawn / max(dot(n, up), 0.2));
  // The floor of the sea stays as it is: raised, its rocks would crowd right under the surface.
  else all *= smoothstep(-0.5, 0.0, metres);
  // Along u, v & upwards
  vec3 flat_ = n - up * dot(n, up);
  float c = dot(alongU, alongV), a = dot(flat_, alongU), b = dot(flat_, alongV);
  outLift = vec4(vec3(a - c * b, b - c * a, 0.0) / (1.0 - c * c) + vec3(0.0, 0.0, dot(n, up)), 0.0) * all + vec4(0.0, 0.0, 0.0, lift.x);
}`;

const lifts = (() => {
  let maker = null, fine = null, frame_ = null, exag = 0;
  const slots = [], reading = [], toRead = [], toSettle = new Set();
  let able = null; // whether the card can paint such maps

  const texture = (res, format, levels = 1) => {
    const tex = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + LIFT_UNITS[0]);
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texStorage2D(gl.TEXTURE_2D, levels, format, res, res);
    const smooth = format === gl.RGBA16F;
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, levels > 1 ? gl.LINEAR_MIPMAP_LINEAR : smooth ? gl.LINEAR : gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, smooth ? gl.LINEAR : gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return tex;
  };

  // Square of FINE_QUADS quads with its skirts, drawn for each of the nodes of `buf`
  const buildFine = () => {
    const N = FINE_QUADS + 1, data = [], idx = [];
    for (let k = 0; k < N * N; k++) data.push((k % N) / FINE_QUADS, Math.floor(k / N) / FINE_QUADS, 0);
    for (let y = 0; y < FINE_QUADS; y++) for (let x = 0; x < FINE_QUADS; x++) {
      const a = y * N + x;
      idx.push(a, a + 1, a + N + 1, a, a + N + 1, a + N);
    }
    // Its sides, turning so that the skirts face outwards
    for (const at of [(i) => i, (i) => N * N - 1 - i, (i) => (N - 1 - i) * N, (i) => i * N + N - 1]) {
      const start = data.length / 3;
      for (let i = 0; i < N; i++) data.push((at(i) % N) / FINE_QUADS, Math.floor(at(i) / N) / FINE_QUADS, 1);
      for (let i = 0; i < FINE_QUADS; i++) idx.push(at(i), start + i, start + i + 1, at(i), start + i + 1, at(i + 1));
    }
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 12, 0);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 1, gl.FLOAT, false, 12, 8);
    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.enableVertexAttribArray(4);
    gl.vertexAttribDivisor(4, 1);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array(idx), gl.STATIC_DRAW);
    gl.bindVertexArray(null);
    return { vao, buf, count: idx.length };
  };

  const start = () => {
    maker = linkProgram(LIFT_VS, LIFT_FS, ["uCenter", "uFace", "uOrigin", "uStep", "uReliefScale", "uDetail", "uSide", "uTex", "uRocks", "uLight", "uKinds", "uShore", "uMatColor", "uMatLarge", "uMatScale", "uPerMetre", "uCellM", "uSteep", "uRises"]);
    frame_ = gl.createFramebuffer();
    fine = buildFine();
  };

  // Paints the map of a tile into `tex`
  const paint = (item, tex, res) => {
    const at = maker.loc, { entry, face, u0, v0, step } = item;
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
    gl.viewport(0, 0, res, res);
    gl.uniform3f(at.uCenter, ...cubeToSphere(face, u0 + 0.5 * step, v0 + 0.5 * step));
    gl.uniform1i(at.uFace, face);
    gl.uniform2f(at.uOrigin, u0, v0);
    gl.uniform1f(at.uStep, step);
    gl.uniform2f(at.uDetail, ((u0 + 1) * 32768) % 1024, ((v0 + 1) * 32768) % 1024);
    gl.uniform1f(at.uSide, res);
    gl.uniform4f(at.uRises, ...(entry.stitch || "0,0,0,0").split(",").map(Number));
    [entry.tex, entry.rocks, entry.light, entry.kinds, null, entry.shore].forEach((t, k) => {
      if (!t) return;
      gl.activeTexture(gl.TEXTURE0 + k);
      gl.bindTexture(gl.TEXTURE_2D, t);
    });
    gl.bindBuffer(gl.ARRAY_BUFFER, entry.heightBuf);
    gl.enableVertexAttribArray(2);
    gl.vertexAttribPointer(2, 3, gl.FLOAT, false, 16, 0);
    gl.enableVertexAttribArray(3);
    gl.vertexAttribPointer(3, 1, gl.FLOAT, false, 16, 12);
    gl.drawElements(gl.TRIANGLES, patchGrid.dense.surfaceCount, gl.UNSIGNED_SHORT, patchGrid.dense.offset);
  };

  const beginPaint = (scales) => {
    const at = maker.loc;
    gl.useProgram(maker.program);
    gl.bindFramebuffer(gl.FRAMEBUFFER, frame_);
    gl.bindVertexArray(patchGrid.vao);
    gl.disable(gl.DEPTH_TEST);
    gl.disable(gl.CULL_FACE);
    gl.disable(gl.BLEND);
    ["uTex", "uRocks", "uLight", "uKinds"].forEach((name, k) => gl.uniform1i(at[name], k));
    gl.uniform1i(at.uMatColor, 4);
    gl.uniform1i(at.uShore, 5);
    gl.activeTexture(gl.TEXTURE4);
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, materials.color);
    gl.uniform1iv(at.uMatLarge, LARGE_LAYERS);
    gl.uniform3f(at.uMatScale, ...scales.repeats);
    gl.uniform1f(at.uPerMetre, scales.perMetre);
    gl.uniform1f(at.uCellM, scales.cellM);
    gl.uniform1f(at.uReliefScale, exag);
    gl.uniform1f(at.uSteep, drawnSteepness(exag));
  };

  // How far the ground rises at each vertex, for the camera & what stands on the ground: asked now, read a few frames later
  const ask = (item) => {
    const buffer = gl.createBuffer(), n = TILE_MESH_RES;
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, buffer);
    gl.bufferData(gl.PIXEL_PACK_BUFFER, n * n * 16, gl.STREAM_READ);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, item.entry.lift, 0);
    gl.readPixels(0, 0, n, n, gl.RGBA, gl.FLOAT, 0);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
    reading.push({ item, buffer, fence: gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0) });
  };
  const receive = () => {
    while (reading.length && gl.getSyncParameter(reading[0].fence, gl.SYNC_STATUS) === gl.SIGNALED) {
      const { item, buffer, fence } = reading.shift();
      const n = TILE_MESH_RES, all = new Float32Array(n * n * 4), raise = new Float32Array(n * n);
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, buffer);
      gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, all);
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
      gl.deleteBuffer(buffer);
      gl.deleteSync(fence);
      // Points move along the slope: above a given place, the ground rises by as much over the cosine of the slope.
      const metre = 1 / (state.params.planet.radius_km * 1000 * item.exag);
      for (let k = 0; k < n * n; k++) {
        const [x, y, z] = [all[k * 4], all[k * 4 + 1], all[k * 4 + 2]], d2 = x * x + y * y + z * z;
        raise[k] = d2 < 1e-6 ? 0 : (Math.sign(z) * d2 / Math.max(Math.abs(z), 0.12 * Math.sqrt(d2))) * metre;
      }
      item.entry.raise = raise;
      toSettle.add(item);
    }
  };

  // Plants & stones stand on the ground as it is drawn: their tile may be coarser than those drawn over it.
  let settledAt = 0;
  const settle = () => {
    if (!toSettle.size || performance.now() - settledAt < 250) return;
    settledAt = performance.now();
    const owners = new Map();
    for (const it of toSettle) {
      const x = Math.round((it.u0 + 1) / it.step), y = Math.round((it.v0 + 1) / it.step);
      for (let up = 0; it.level - up >= PLANT_LEVEL; up++) {
        const key = tileKey(it.entry.version, it.entry.layer, it.face, it.level - up, x >> up, y >> up);
        const owner = state.tileCache.get(key);
        if (owner?.scatter) owners.set(key, { owner, face: it.face, level: it.level - up, x: x >> up, y: y >> up });
      }
    }
    toSettle.clear();
    for (const { owner, face, level, x, y } of owners.values()) {
      // The finest ground known at each place
      const grounds = [];
      for (let down = MAX_LOD_LEVEL - level; down >= 0; down--) {
        const n = 1 << down;
        grounds.push({ n, tiles: Array.from({ length: n * n }, (_, k) => state.tileCache.get(tileKey(owner.version, owner.layer, face, level + down, x * n + (k % n), y * n + ((k / n) | 0)))) });
      }
      const { words } = owner.scatter, heights = new Float32Array(words.buffer, words.byteOffset, words.length);
      for (let i = 0; i < words.length; i += 4) {
        const u = (words[i] & 0xffff) / 65535, v = (words[i] >>> 16) / 65535;
        for (const { n, tiles } of grounds) {
          const tx = Math.min(n - 1, (u * n) | 0), ty = Math.min(n - 1, (v * n) | 0), tile = tiles[ty * n + tx];
          if (!tile?.raise) continue;
          heights[i + 1] = heightIn(tile, u * n - tx, v * n - ty);
          break;
        }
      }
      gl.bindBuffer(gl.ARRAY_BUFFER, owner.scatter.buf);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, words);
      owner.scatter.places = null;
    }
  };

  // Lowest & highest ground of each square of the finest depth, then of those twice as large...
  const boundsOf = (entry) => {
    if (entry.bounds) return entry.bounds;
    let side = 4 << FINE_DEPTH;
    const quads = TILE_LAST / side, first = { side, low: new Float32Array(side * side).fill(Infinity), high: new Float32Array(side * side).fill(-Infinity) };
    for (let y = 0; y < TILE_LAST + 1; y++) for (let x = 0; x < TILE_LAST + 1; x++) {
      const h = entry.rawHeights[y * TILE_MESH_RES + x];
      for (const j of new Set([Math.min(side - 1, (y / quads) | 0), Math.max(0, Math.ceil(y / quads) - 1)])) for (const i of new Set([Math.min(side - 1, (x / quads) | 0), Math.max(0, Math.ceil(x / quads) - 1)])) {
        const k = j * side + i;
        first.low[k] = Math.min(first.low[k], h);
        first.high[k] = Math.max(first.high[k], h);
      }
    }
    const all = [first];
    while (all.length <= FINE_DEPTH) {
      const from = all[0];
      side = from.side / 2;
      const next = { side, low: new Float32Array(side * side), high: new Float32Array(side * side) };
      for (let k = 0; k < side * side; k++) {
        const at = 2 * ((k / side) | 0) * from.side + 2 * (k % side), four = [at, at + 1, at + from.side, at + from.side + 1];
        next.low[k] = Math.min(...four.map((i) => from.low[i]));
        next.high[k] = Math.max(...four.map((i) => from.high[i]));
      }
      all.unshift(next);
    }
    return (entry.bounds = all);
  };

  // Squares of a tile to draw with finer triangles, and which sixteenths they replace
  const squares = (item, cam, spacing, metre) => {
    const { face, u0, v0, step, entry } = item, bounds = boundsOf(entry), out = [];
    let cells = 0;
    const [tanX, tanY] = lifts.tan;
    const visit = (depth, x, y) => {
      const { side, low, high } = bounds[depth], k = y * side + x, size = step / side;
      const mid = cubeToSphere(face, u0 + (x + 0.5) * size, v0 + (y + 0.5) * size);
      const middle = 1 + 0.5 * (low[k] + high[k]) * exag;
      const reach = Math.hypot(0.72 * size, 0.5 * (high[k] - low[k]) * exag) + 3 * metre;
      const to = [0, 1, 2].map((i) => mid[i] * middle - cam.camPos[i]);
      const away = (Math.hypot(...to) - reach) / metre;
      const finer = depth < FINE_DEPTH && away < (FINE_REACH * spacing) / 2 ** (depth + 1) && spacing / 2 ** (depth + 1) > 0.07;
      if (depth === 0) {
        if (!finer) return;
        cells |= 1 << k;
      }
      if (finer) {
        for (let q = 0; q < 4; q++) visit(depth + 1, 2 * x + (q & 1), 2 * y + (q >> 1));
        return;
      }
      const z = v3Dot(to, cam.camFwd);
      if (z < -reach || Math.abs(v3Dot(to, cam.camRight)) - z * tanX > reach * Math.hypot(1, tanX) || Math.abs(v3Dot(to, cam.camUp)) - z * tanY > reach * Math.hypot(1, tanY)) return;
      out.push(x / side, y / side, 1 - 1 / side, 0);
    };
    for (let k = 0; k < 16; k++) visit(0, k & 3, k >> 2);
    return { cells, nodes: out };
  };

  return {
    tan: [1, 1],
    // Paints the missing maps & chooses the triangles of each tile, before anything is drawn.
    prepare(drawList, cam, reliefExag, scales) {
      able ??= Boolean(gl.getExtension("EXT_color_buffer_float"));
      exag = reliefExag;
      for (const item of drawList) item.dense = !item.part && item.level === MAX_LOD_LEVEL && item.ratio > 0.3;
      if (!able || exag <= 0) return;
      if (!maker) start();
      receive();
      const metre = 1 / (state.params.planet.radius_km * 1000);
      lifts.tan = scales.tan;
      const wanting = drawList.filter(({ level, entry }) => level >= LIFT_LEVEL && entry.kinds && entry.liftOf !== (entry.stitch || ""));
      let painting = false;
      const open = () => { if (!painting) beginPaint(scales); painting = true; };
      const done = new Set();
      for (const item of wanting.slice(0, 48)) {
        const { entry } = item;
        if (done.has(entry)) continue;
        done.add(entry);
        const first = !entry.lift;
        if (first) entry.lift = texture(TILE_MESH_RES, gl.RGBA16F);
        open();
        paint(item, entry.lift, TILE_MESH_RES);
        entry.liftOf = entry.stitch || "";
        if (first && item.level >= PLANT_LEVEL) toRead.push({ ...item, exag });
      }
      while (toRead.length && reading.length < 24) {
        open();
        const item = toRead.shift();
        if (item.entry.lift) ask(item);
      }

      // Tiles around the camera
      const near = [];
      for (const item of drawList) {
        item.fine = null;
        if (QUALITY === 0 || item.part || item.level !== MAX_LOD_LEVEL || !item.entry.lift) continue;
        const spacing = (item.step * 0.7854) / TILE_LAST / metre;
        const mid = cubeToSphere(item.face, item.u0 + 0.5 * item.step, item.v0 + 0.5 * item.step);
        const h = Math.max(1 + item.entry.minH * exag, Math.min(1 + item.entry.maxH * exag, cam.camR));
        const away = Math.hypot(...[0, 1, 2].map((i) => mid[i] * h - cam.camPos[i])) / metre - 0.72 * item.step / metre;
        if (away < 0.5 * FINE_REACH * spacing) near.push({ item, spacing, away });
      }
      near.sort((a, b) => a.away - b.away);
      const res = QUALITY === 2 ? 1024 : 512;
      let budget = 2;
      for (const { item, spacing } of near.slice(0, FINE_SLOTS)) {
        const { entry } = item, sign = (entry.stitch || "") + exag;
        let slot = slots.find((s) => s.entry === entry);
        if (!slot || slot.sign !== sign) {
          if (budget-- <= 0) continue;
          if (!slot && slots.length < FINE_SLOTS) slots.push((slot = { lift: texture(res, gl.RGBA16F, Math.log2(res) + 1), ground: texture(TILE_MESH_RES, gl.RGBA32F) }));
          slot ??= slots.reduce((a, b) => (a.used < b.used ? a : b));
          Object.assign(slot, { entry, sign });
          open();
          paint(item, slot.lift, res);
          gl.activeTexture(gl.TEXTURE0 + LIFT_UNITS[1]);
          gl.bindTexture(gl.TEXTURE_2D, slot.lift);
          gl.generateMipmap(gl.TEXTURE_2D);
          // The same heights as those of the vertices, straight from their buffer
          gl.bindTexture(gl.TEXTURE_2D, slot.ground);
          gl.bindBuffer(gl.PIXEL_UNPACK_BUFFER, entry.heightBuf);
          gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
          gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, TILE_MESH_RES, TILE_MESH_RES, gl.RGBA, gl.FLOAT, 0);
          gl.bindBuffer(gl.PIXEL_UNPACK_BUFFER, null);
        }
        slot.used = state.frameCounter;
        const { cells, nodes } = squares(item, cam, spacing, metre);
        if (cells) item.fine = { slot, cells, nodes: new Float32Array(nodes) };
      }
      settle();
      if (painting) {
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        gl.enable(gl.CULL_FACE);
        gl.enable(gl.DEPTH_TEST);
      }
      gl.activeTexture(gl.TEXTURE0);
    },
    // Draws a tile with a program made from VS_SRC, whose uniforms of the tile are set. Leaves patchGrid.vao bound.
    draw(at, item, mode = gl.TRIANGLES) {
      const { entry, part, fine: near } = item, lifted = entry.lift && exag > 0;
      const metre = 1 / (state.params.planet.radius_km * 1000);
      gl.uniform1f(at.uLifted, lifted ? (near ? 2 : 1) : 0);
      gl.uniform1f(at.uMetre, metre);
      gl.uniform2f(at.uSpacing, (item.step * 0.7854) / TILE_LAST / metre, 1 / TILE_LAST);
      [entry.lift, near?.slot.lift, near?.slot.ground].forEach((tex, k) => {
        gl.uniform1i([at.uLift, at.uLiftFine, at.uGround][k], LIFT_UNITS[k]);
        gl.activeTexture(gl.TEXTURE0 + LIFT_UNITS[k]);
        gl.bindTexture(gl.TEXTURE_2D, tex || noRocks);
      });
      gl.activeTexture(gl.TEXTURE0);
      const run = ({ offset, count }) => gl.drawElements(mode, count, gl.UNSIGNED_SHORT, offset);
      if (!near) run(part || (item.dense ? patchGrid.dense : patchGrid));
      else {
        patchGrid.dense.sixteenths.forEach((cell, k) => { if (!(near.cells & (1 << k))) run(cell); });
        if (near.nodes.length) {
          gl.bindVertexArray(fine.vao);
          gl.bindBuffer(gl.ARRAY_BUFFER, fine.buf);
          gl.bufferData(gl.ARRAY_BUFFER, near.nodes, gl.STREAM_DRAW);
          gl.vertexAttribPointer(4, 4, gl.FLOAT, false, 16, 0);
          gl.drawElementsInstanced(mode, fine.count, gl.UNSIGNED_SHORT, 0, near.nodes.length / 4);
          gl.bindVertexArray(patchGrid.vao);
        }
      }
    },
  };
})();

// Height of the drawn triangles of a tile, in its units
function heightIn({ rawHeights, raise }, u, v) {
  const x = Math.max(0, Math.min(1, u)) * TILE_LAST, y = Math.max(0, Math.min(1, v)) * TILE_LAST;
  const i = Math.min(TILE_LAST - 1, x | 0), j = Math.min(TILE_LAST - 1, y | 0), fx = x - i, fy = y - j, k = j * TILE_MESH_RES + i;
  const h = (n) => rawHeights[n] + (raise ? raise[n] : 0);
  const a = h(k), d = h(k + TILE_MESH_RES + 1);
  if (fx > fy) {
    const b = h(k + 1);
    return a + (b - a) * fx + (d - b) * fy;
  }
  const c = h(k + TILE_MESH_RES);
  return a + (d - c) * fx + (c - a) * fy;
}
