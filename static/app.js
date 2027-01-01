// WorldForge — WebGL2 Cube-Sphere Quadtree LoD Globe + Incremental Pipeline UI

const TILE_MESH_RES = 129;
const TILE_TEX_RES = 256;
const ROCK_TEX_RES = 128;
// ~0.6 m per pixel on a planet like the Earth; the shader goes further.
const MAX_LOD_LEVEL = 16;
// Last level whose tiles also hold the view from a satellite, see satellite.rs
const LAST_SPACE_LEVEL = 12;
// Level whose tiles carry trees & boulders (`SCATTER_LEVELS` of flora.rs): never skipped on the way to finer ones
const PLANT_LEVEL = 14;
const SHADOW_REACH_M = 150; // around the camera, plants out of sight still cast their shadows
// The server draws two tiles at a time with all processors: more requests would only wait there, out of
// reach of the priorities & of what the camera no longer sees.
const MAX_CONCURRENT_FETCH = 6;
// Those for ground hidden behind the relief, once all that is on screen has come
const MAX_HIDDEN_FETCH = 5;
const TILE_TIMEOUT_MS = 45000;
const MAX_CACHE_TILES = 1200;

const state = {
  params: null,
  presets: [],
  version: 1,
  layer: "physical",
  view: null, // { version, layer } on screen; lags behind the two above until their tiles arrive
  viewDeadline: 0,
  lat: 0.25,
  lon: -0.4,
  altitude: 1.75, // Distance from surface target point (down to ~160m for 10m-scale detail)
  heading: 0.0,   // Yaw around local surface normal (radians)
  pitch: 0.0,     // Tilt from nadir (0 = straight down, PI/2 = horizontal, more looking up, see highestTilt)
  roll: 0.0,      // Bank/roll around camera view axis (radians)
  autoRotate: true,
  relief3D: true,
  windOverlay: false,
  currentOverlay: false,
  showWater: true,
  satellite: true, // from afar, the physical map looks as from a satellite
  showPlants: true, // trees, grass & boulders, see trees.js
  showAxis: false, // rotation axis, equator, tropics & polar circles, under the real sunlight
  sunElevation: 36.8, // degrees above the horizon, in close views
  clouds: true,
  fog: true, // in valleys & over the sea
  wireframe: false,
  windField: null, // { w, h, data: Float32Array }
  currentField: null, // same, for ocean currents
  dragging: false,
  dragMode: null, // "pan" | "look" | "roll"
  dragMoved: false,
  lastX: 0,
  lastY: 0,
  keysDown: new Set(),
  flight: null, // zoom under way towards a double-clicked point, see flyToClientPos
  lastCam: null,
  debounceTimer: null,
  flatBlobUrl: null,
  inFlight: 0,
  inFlightMap: new Map(), // key -> { controller, ver, layer, neededFrame }
  tileCache: new Map(), // key -> { state: 'loading'|'ready', tex, heightBuf, rawHeights, lastUsed, version, layer, minH, maxH }
  pendingQueue: [],
  pendingKeys: new Set(),
  frameCounter: 0,
  lowestGround: -0.047, // lowest ground on screen in the last frame, which bounds the horizon
};

// ---------------- WebGL2 Setup ----------------
const canvas = document.getElementById("globeCanvas");
const gl = canvas.getContext("webgl2", { antialias: false, depth: false, alpha: true });
const anisoExt =
  gl.getExtension("EXT_texture_filter_anisotropic") ||
  gl.getExtension("WEBKIT_EXT_texture_filter_anisotropic");
const maxAniso = anisoExt ? Math.min(16, gl.getParameter(anisoExt.MAX_TEXTURE_MAX_ANISOTROPY_EXT)) : 1;

// Shadows of the mountains, worked out by the server for a sun that stands still, see light.rs.
// `light` holds the slopes of a pixel, how high the ground rises towards the sun & its share of the sky.
const SUN_SHADE = `
uniform sampler2D uLight;
uniform float uSteep; // how many times steeper than in reality the relief is drawn, 0 without light.rs
// "spread" is how much "light" changes from a pixel to the next, for edges finer than that to stay smooth.
float sunShade(float light, float spread, vec3 up, vec3 L) {
  if (uSteep <= 0.0) return 1.0;
  float high = dot(L, up);
  vec3 flatL = L - up * high, east = normalize(cross(vec3(0.0, 1.0, 0.0), up));
  float run = max(length(flatL), 1e-4), rise = uSteep * 0.5 * light / max(1.004 - light, 1e-3);
  // Under another sun, these shadows would be wrong.
  float same = smoothstep(0.90, 0.98, dot(flatL / run, east * 0.790 + cross(up, east) * 0.613));
  // The sun is a disk: it sets behind a ridge little by little, over a stretch of ground that grows with the distance
  // to this ridge. To this adds up what a byte cannot tell.
  float aim = high / run, left = 1.004 - min(light, 1.0);
  float soft = 0.010 * (1.0 + aim * aim) + uSteep * 0.5 / (left * left) * (0.004 + spread);
  return mix(1.0, smoothstep(-soft, soft, aim - rise), same);
}
float sunShade(float light, vec3 up, vec3 L) { return sunShade(light, 0.0, up, L); }`;

const VS_SRC = `#version 300 es
precision highp float;

layout(location = 0) in vec2 aGridUV; // [0, 1] x [0, 1]
layout(location = 1) in float aSkirt; // 0.0 normal, 1.0 skirt drop
layout(location = 2) in vec3 aRelief; // height, d(height)/du, d(height)/dv
layout(location = 3) in float aTop; // altitude of the reference level of the beds (m)
// Square of the tile covered by the grid: corner, 1 - side, and 0 if it is finer than the heights of the tile, see
// displace.js. An array that is left out reads as 0, 0, 0, 1: the whole tile.
layout(location = 4) in vec4 aNode;

uniform mat4 uViewProjRot;
uniform vec3 uCenter; // direction of the middle of the tile
uniform vec3 uFromCam; // the same, seen from the camera, computed in double precision
uniform int uFace;
uniform vec2 uOrigin;
uniform float uStep;
uniform float uReliefScale;
uniform vec2 uDetail; // position of the tile corner on the detail lattice

out vec2 vUV;
out vec3 vWorldDir;
out vec3 vRelPos;
out float vHeight;
out float vTop;
out vec3 vNormal;
out vec3 vTanU;
out vec3 vTanV;
out vec3 vFlatU;
out vec3 vFlatV;
out vec2 vDetail;
out vec2 vLift;

${CUBE_AXES}${LIFT_GLSL}
// Everything is counted from the middle of the tile: single precision would shake the ground by
// half a meter if positions were counted from the center of the planet.
vec3 shiftTo(vec2 uv) {
  vec2 fromMid = (uv - 0.5) * uStep;
  vec2 mid = uOrigin + 0.5 * uStep;
  vec3 e = (cubeAxisU(uFace) * fromMid.x + cubeAxisV(uFace) * fromMid.y) / sqrt(1.0 + dot(mid, mid));
  float q = 2.0 * dot(uCenter, e) + dot(e, e);
  float root = sqrt(1.0 + q);
  return e - (uCenter + e) * (q / (root * (1.0 + root)));
}

void main() {
  float side = 1.0 - aNode.z;
  vec2 uv = aNode.xy + aGridUV * side;
  vec4 ground = vec4(aRelief, aTop);
  vec3 shift = shiftTo(uv), dir = uCenter + shift;
  if (aNode.w < 0.5) {
    // Every other vertex slides to its neighbor before the triangles twice as large take over, then again...
    for (float gap = side / ${FINE_QUADS}.0; gap < 0.75 * uSpacing.y; gap *= 2.0) {
      ground = groundAt(uv);
      float metres = length(uFromCam + shift + dir * (ground.x * uReliefScale)) / uMetre;
      float away = metres / (${FINE_REACH}.0 * uSpacing.x * gap / uSpacing.y);
      uv -= 2.0 * gap * fract(uv / (2.0 * gap)) * clamp(away / 0.3 - 2.333, 0.0, 1.0);
      shift = shiftTo(uv);
      dir = uCenter + shift;
    }
    ground = groundAt(uv);
    float close = sharpAt(length(uFromCam + shift + dir * (ground.x * uReliefScale)) / uMetre);
    if (close > 0.0) ground = mix(ground, roundAt(uv), close);
  }
  float u = uOrigin.x + uv.x * uStep;
  float v = uOrigin.y + uv.y * uStep;

  float aHeight = ground.x;
  vec3 relPos = uFromCam + shift + dir * (aHeight * uReliefScale);

  vUV = uv;
  vDetail = uDetail + uv * (uStep * 32768.0);
  vWorldDir = dir;
  vRelPos = relPos;
  vHeight = aHeight;
  vTop = ground.w;

  // Smooth terrain normal from the analytic surface tangents (no flat-shaded triangles)
  float invLen = 1.0 / sqrt(1.0 + u * u + v * v);
  vec3 axU = cubeAxisU(uFace);
  vec3 axV = cubeAxisV(uFace);
  vFlatU = (axU - dir * dot(axU, dir)) * invLen;
  vFlatV = (axV - dir * dot(axV, dir)) * invLen;
  vec3 tanU = vFlatU + dir * (ground.y * uReliefScale);
  vec3 tanV = vFlatV + dir * (ground.z * uReliefScale);
  vec3 n = cross(tanU, tanV);
  vNormal = normalize(dot(n, dir) < 0.0 ? -n : n);
  vTanU = normalize(tanU);
  vTanV = normalize(tanV);

  // Rocks stand out along the slope, and skirts go down into it.
  vLift = vec2(0.0);
  if (uLifted > 0.0) {
    float metres = length(relPos) / uMetre, next = clamp(metres / (${FINE_REACH}.0 * uSpacing.x), 0.125, 1.0) * uSpacing.y;
    vec4 lift = liftAt(uv, metres);
    vec3 toU = (liftAt(uv + vec2(next, 0.0), metres) - lift).xyz / length(tanU), toV = (liftAt(uv + vec2(0.0, next), metres) - lift).xyz / length(tanV);
    vLift = vec2(lift.w, sqrt(dot(toU, toU) + dot(toV, toV)) * uMetre / (next * uStep));
    relPos += (normalize(vFlatU) * lift.x + normalize(vFlatV) * lift.y + dir * lift.z) * uMetre;
  }
  // The faces of the cube only meet roughly: longer ones there.
  bool lone = uLifted < 0.5 || max(abs(u), abs(v)) > 0.9999999;
  relPos -= (lone ? dir * 0.025 : normalize(dir + vNormal) * (aNode.w < 0.5 ? 0.05 * side : mix(0.006, 0.025, smoothstep(30.0, 120.0, length(relPos) / uMetre)))) * (aSkirt * uStep);
  // They also slip under the next tile, whose rocks do not stand out quite as much.
  if (!lone) relPos += (tanU * (float(uv.x == 1.0) - float(uv.x == 0.0)) + tanV * (float(uv.y == 1.0) - float(uv.y == 0.0))) * (aSkirt * uStep * 0.5 * uSpacing.y);
  gl_Position = uViewProjRot * vec4(relPos, 1.0);
}`;

// Size of the columns of beds sent by the server, and width of the texture that holds them
const BED_CELLS = 32768;
const BED_WIDTH = 2048;

const FS_SRC = `#version 300 es
precision highp float;
precision highp sampler2DArray;
precision highp usampler2D;

in vec2 vUV;
in vec3 vWorldDir;
in vec3 vRelPos;
in float vHeight;
in float vTop;
in vec3 vNormal;
in vec3 vTanU;
in vec3 vTanV;
in vec3 vFlatU;
in vec3 vFlatV;
in vec2 vDetail;
in vec2 vLift; // how far the closest texture already moved the mesh (m), and how steeply

uniform sampler2D uTex;
uniform vec3 uLightDir;
uniform float uWireframe;
uniform float uAtmoStrength;
uniform float uCellM; // size of a cell of the detail lattice (m)
uniform float uPerMetre; // cells of the detail lattice per metre of height
uniform sampler2D uColumns; // beds of each rock from the top down, see loadBeds
uniform int uBedRows[48]; // column of each rock, -1 for those without beds
uniform float uBedCell; // height of a cell of the columns (m), 0 before they are known
uniform sampler2D uRocks; // color of the bare rock & how much of it shows
uniform sampler2DArray uMatColor; // see materials.js
uniform sampler2DArray uMatShape;
uniform vec3 uMatMean[${MATERIAL_COUNT}];
uniform vec2 uMatDull[${MATERIAL_COUNT}]; // mean dullness & share of the sky
uniform int uMatLarge[${MATERIAL_COUNT}]; // what each one looks like at larger scales
uniform usampler2D uKinds; // which rock lies there: a layer of the materials
uniform sampler2D uSpace; // the ground as a satellite sees it
uniform float uSatellite; // 1 if the tile has it
uniform sampler2D uShore; // fresh water & its depth, distance to the sea, sand: see shore_bytes in lod.rs
uniform vec3 uMatScale; // repeats per cell of the detail lattice: close, middle & far
uniform float uNatural; // 1 on the physical map, less on the others, whose colors have a meaning
uniform float uNight; // 1 to darken the side away from the sun
uniform vec3 uCut; // direction (x, z) of the quarter removed by the cutaway, and 1 if there is one
uniform float uSea; // 1 when the sea is drawn over its floor
uniform vec2 uDetail;
uniform float uStep;

out vec4 outColor;
${LIGHT_GLSL}
${AMBIENT_GLSL}
${GROUND_NOISE}// The same on the lattice of the details, without a seam where it starts again: "scale" is a power of two
float tileNoise(vec2 q, float scale) {
  vec2 p = q * scale, c = floor(p), f = p - c;
  uint last = uint(1024.0 * scale) - 1u;
  uvec2 a = uvec2(ivec2(c)) & last, b = (a + 1u) & last;
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash21(a), hash21(uvec2(b.x, a.y)), f.x), mix(hash21(uvec2(a.x, b.y)), hash21(b), f.x), f.y);
}

// Beds around a depth, averaged over the given number of cells: shade, warmth, hardness in [-1.28, 1.28], and joint
const int BED_CELLS = ${BED_CELLS}, BED_WIDTH = ${BED_WIDTH};
vec4 bedCell(int column, int level, int i) {
  int n = BED_CELLS >> level;
  i = ((i % n) + n) % n + 2 * BED_CELLS - (2 * BED_CELLS >> level);
  return texelFetch(uColumns, ivec2(i % BED_WIDTH, i / BED_WIDTH + column * (2 * BED_CELLS / BED_WIDTH)), 0);
}
vec4 bedsAt(int column, float depth, float reach) {
  if (uBedCell <= 0.0) return vec4(0.0);
  float lod = clamp(log2(reach), 0.0, 13.0);
  int level = int(lod);
  vec4 found[2];
  for (int k = 0; k < 2; k++) {
    float p = depth / float(1 << (level + k)) - 0.5, i = floor(p);
    found[k] = mix(bedCell(column, level + k, int(i)), bedCell(column, level + k, int(i) + 1), p - i);
  }
  vec4 v = mix(found[0], found[1], lod - float(level));
  return vec4((v.xyz * 255.0 - 128.0) / 100.0, v.w);
}

const int SAND = 44, GRASS = ${GRASS_LAYER}, SOIL = ${GRASS_LAYER + 1};
bool isLoose(int kind) { return kind == 43 || kind == 45 || kind == 46; } // alluvium, till & ooze

// "dull" is the square of the width of the GGX lobe: 0 for a mirror, 1 for chalk
struct Matter { vec3 tone; float high; float sky; vec2 slope; float dull; };

// A texture laid in patches, each shifted, and mirrored or turned at random, so that no pattern comes back. Where
// two meet, what stands out covers the rest, as along a joint. "shape" returns real slopes, not those of the normal.
void lay(float layer, vec2 q, vec2 qx, vec2 qy, uint last, float turned, out vec4 color, out vec4 shape) {
  // "last" + 1 patches before they start again, so that there is no seam where the lattice does
  vec2 s = vec2(q.x + 0.5 * q.y, q.y), i = floor(s), f = s - i;
  float under = step(f.x + f.y, 1.0);
  vec3 w = under > 0.5 ? vec3(1.0 - f.x - f.y, f.y, f.x) : vec3(f.x + f.y - 1.0, 1.0 - f.x, 1.0 - f.y);
  w = w * w;
  w = w * w * w;
  // What hardly counts is left out, without a jump.
  w = max(w / (w.x + w.y + w.z) - 0.10, 0.0);
  color = vec4(0.0);
  shape = vec4(0.0);
  float total = 0.0;
  for (int k = 0; k < 3; k++) {
    if (w[k] <= 0.0) continue;
    uvec2 at = uvec2(ivec2(i + (under > 0.5 ? vec2(k == 2, k == 1) : vec2(k != 1, k != 2)))) & last;
    vec2 shift = vec2(hash21(at), hash21(at + 977u));
    float a = turned * (shift.x - 0.5);
    mat2 way = turned > 0.0 ? mat2(cos(a), sin(a), -sin(a), cos(a)) : mat2(shift.x > 0.5 ? -1.0 : 1.0, 0.0, 0.0, 1.0);
    vec3 p = vec3(way * q + shift * 7.0, layer);
    vec4 c = textureGrad(uMatColor, p, way * qx, way * qy), g = textureGrad(uMatShape, p, way * qx, way * qy);
    float share = w[k] * (0.05 + c.a * c.a);
    color += c * share;
    shape += vec4((g.xy * 2.0 - 1.0) * way, g.z, g.w * 2.0) * share;
    total += share;
  }
  color /= total;
  shape /= total;
  // Slopes too small to be seen are still in the last channel.
  float lean = min(dot(shape.xy, shape.xy), 0.96);
  shape.w = max(shape.w - lean, 0.002);
  shape.xy /= sqrt(1.0 - lean);
}

${HIGH_GLSL}${SINK_GLSL}
// A material at three scales: the grain at one's feet, blocks & patches, and whole hillsides; and a fourth
// one for the last meters. Slopes of the scales add up, as those of reliefs laid one over the other.
Matter matter(int kind, vec2 q, vec2 qx, vec2 qy, vec2 fine, bool flatGround, bool rock) {
  float wide = float(uMatLarge[kind]);
  // Seen from above, leaves, beds & prisms would paint stripes on the ground: it shows their joints instead.
  if (flatGround && rock && wide >= 52.0) {
    if (wide == 55.0) kind = 7; // andesite, a lava without prisms
    wide = 53.0;
  }
  // Whole hillsides of folded leaves stand in slabs too.
  float huge = rock && wide == 52.0 ? 51.0 : wide;
  // Ground seen from above has no up: turning the larger scales breaks the pattern.
  mat2 turn = flatGround ? mat2(2.0, 1.0, -1.0, 2.0) * 0.5 : mat2(1.0);
  float turned = rock ? 0.0 : kind == SAND ? 0.8 : 6.2832;
  // Blades of grass & grains of sand do not exist at the size of a field.
  float big = rock ? 0.9 : kind == SAND ? 0.30 : kind == GRASS ? 0.22 : 0.40;
  // Repeats of the smallest scale per pixel: past a third, only its mean is left, and its slopes as roughness.
  float grain = max(length(qx), length(qy)) * uMatScale.x;
  const float DRY = 0.55; // dullness of the walls, which only add their slopes & their wet streaks
  // How deep the hollows of a material are on the whole is already in the color of the place: they count from its mean.
  Matter m = Matter(vec3(1.0), 0.5, 0.86, vec2(0.0), uMatDull[kind].x);
  // "fine" is "q" counted from a corner at most 16 cells away: smaller scales need more digits than are left in "q".
  // One loop, for a single copy of what it does: written out four times, the shader takes an age to compile.
  for (int k = 0; k < 4; k++) {
    float scale = k == 0 ? uMatScale.x : k == 1 ? uMatScale.y : k == 2 ? uMatScale.z : uMatScale.x * 8.0;
    float seen = k == 0 ? 1.0 - smoothstep(0.15, 0.3, grain) : k == 3 ? (1.0 - smoothstep(0.0012, 0.004, grain)) * (kind == SAND ? 0.4 : 0.7) : big;
    if (seen <= 0.0) continue;
    int one = k == 1 ? int(wide) : k == 2 ? int(huge) : kind;
    bool large = k == 1 || k == 2;
    mat2 way = large ? turn * scale : mat2(scale);
    vec4 color, shape;
    lay(float(one), way * (large ? q : fine) + (k == 1 ? vec2(0.37, 0.61) : k == 2 ? vec2(0.61, 0.37) : vec2(0.0)), way * qx, way * qy, uint((large ? 256.0 : 4.0) * scale) - 1u, turned, color, shape);
    m.tone *= mix(vec3(1.0), color.rgb / uMatMean[one], seen);
    m.high += (color.a - 0.5) * (k == 0 ? 0.6 * seen : k == 1 ? 0.7 : k == 2 ? 0.5 : 0.3 * seen);
    m.sky *= mix(1.0, shape.z / uMatDull[one].y, k == 2 ? 0.7 * seen : seen);
    m.slope += large ? shape.xy * turn * (rock ? 1.0 : big) * (k == 2 ? 0.85 : 1.0) : shape.xy * seen;
    m.dull += k == 0 ? (shape.w - m.dull) * seen : large ? (shape.w - DRY) * big * big : 0.0;
  }
  m.high = clamp(m.high, 0.0, 1.0);
  if (kind == GRASS) m.slope *= 0.6; // blades bend & let the light through
  m.sky = min(m.sky, 1.0);
  return m;
}

// Share of the satellite view: whole from ~250 km away, none under ~25 km
float fromSpace(float dist) { return uSatellite * smoothstep(0.004, 0.04, dist); }

// ---------------- Light on the relief, finer than the mesh ----------------
${SUN_SHADE}
${SHADOW_GLSL}
struct Relief { vec3 normal; float shade; float sun; float sky; };

// "shade" is the hillshading of maps, for relief seen from too high to be lit.
Relief reliefAt(vec3 up, vec3 L) {
  // Pixels on both sides of a tile are those of its neighbors.
  vec4 t = texture(uLight, (vUV * 255.0 + 0.5) / 256.0);
  vec2 e = (t.xy * 255.0 - 127.0) / 127.0;
  vec2 slope = e / sqrt(max(1.0 - dot(e, e), 0.02));
  Relief r;
  float rise = uSteep * 0.7854;
  vec3 n = cross(vFlatU + up * slope.x * rise, vFlatV + up * slope.y * rise);
  r.normal = normalize(dot(n, up) < 0.0 ? -n : n);
  r.shade = clamp(0.58 + 0.72 * max(dot(normalize(vec3(-2.0 * slope, 1.0)), vec3(-0.62, 0.56, 0.55)), 0.0), 0.58, 1.28);
  r.sun = sunShade(t.z, fwidth(t.z), up, L);
  r.sky = t.w;
  return r;
}

// ---------------- Light on the ground ----------------
struct Ground {
  vec3 matte; // share of the light that it scatters
  vec3 normal;
  float dull; // see Matter
  float shine; // share of the light mirrored by what faces the eye
  float open; // share of the sky that the grain of the surface lets in
  float soft; // how much light travels under the surface, as in snow
};

// Radiance = matte * (sun + sky) + mirrored sun + mirrored sky. "sunShare" is what is left of the sun after all
// shadows, "skyShare" what is seen of the sky among the mountains around, "near" what things nearby leave of it, all but for the grain of the surface.
vec3 lightOn(Ground g, vec3 slopeN, vec3 up, vec3 V, vec3 L, float sunShare, float skyShare, float near) {
  vec3 N = g.normal, H = normalize(L + V);
  float toSun = dot(N, L), toEye = clamp(dot(N, V), 0.03, 1.0);
  // Whatever its grain, a slope turned away from the sun stays in the dark. Hollows lose a low sun first.
  float lit = smoothstep(-0.10, 0.12, dot(slopeN, L)) * clamp(max(toSun, 0.0) + 1.8 * g.open - 0.8 + 2.0 * g.soft, 0.0, 1.0);
  vec3 sun = sunLight(up, L) * sunShare * lit;

  // Rough ground sends light back where it comes from, and hardly darkens towards its edges.
  float back = dot(L, V) - toSun * toEye;
  float uneven = 1.0 + 0.75 * sqrt(g.dull) * (1.0 - g.soft) * (back / (back > 0.0 ? max(max(toSun, toEye), 0.1) : 1.0) - 0.12);
  // Snow scatters blue light further than red.
  vec3 reach = g.soft * vec3(0.20, 0.27, 0.36);
  vec3 fromSun = sun * max((vec3(toSun) + reach) / (1.0 + reach), 0.0) * uneven;

  // The part of the sky that is hidden shows sunny ground instead. In hollows, light bounces between the sides.
  vec3 around = sunLight(up, L) * max(dot(up, L), 0.0) * vec3(0.20, 0.18, 0.15);
  vec3 open = g.open / (1.0 - g.matte * (1.0 - g.open));
  vec3 fromSky = mix(around, skyLight(N, up, L), skyShare) * open * near;

  float width = clamp(g.dull, 0.003, 1.0), cosH = max(dot(N, H), 0.0), cosL = max(toSun, 0.0);
  float peak = cosH * cosH * (width - 1.0) + 1.0;
  float masked = 0.5 / max(cosL * sqrt(toEye * toEye * (1.0 - width) + width) + toEye * sqrt(cosL * cosL * (1.0 - width) + width), 1e-3);
  float fresnel = g.shine + (1.0 - g.shine) * pow(1.0 - clamp(dot(H, V), 0.0, 1.0), 5.0);
  vec3 glare = sun * cosL * min(width / (peak * peak) * masked * fresnel, 40.0);

  // The sky mirrored by a rough surface (Karis 2014), but for what hollows hide of it
  float rough = sqrt(sqrt(width));
  vec4 fit = rough * vec4(-1.0, -0.0275, -0.572, 0.022) + vec4(1.0, 0.0425, 1.04, -0.04);
  vec2 part = vec2(-1.04, 1.04) * (min(fit.x * fit.x, exp2(-9.28 * toEye)) * fit.x + fit.y) + fit.zw;
  float mirrored = max(g.shine * part.x + part.y, 0.0);
  float freely = clamp(pow(toEye + g.open, exp2(-16.0 * rough - 1.0)) - 1.0 + g.open, 0.0, 1.0) * skyShare * near;
  vec3 gleam = skyLight(normalize(mix(reflect(-V, N), N, width)), up, L) * mirrored * freely;

  return g.matte * (1.0 - mirrored) * (fromSun + fromSky) + glare + gleam;
}

// Crystals of snow that happen to face the sun, sown on "q"
float glitter(vec2 q, float pixel, vec3 N, vec3 H, vec3 alongU, vec3 alongV) {
  // One crystal every two millimeters, or per pixel when they are smaller
  float level = max(ceil(log2(max(pixel, 1e-9) * 512.0 * 1.6)), 0.0);
  if (level > 6.0) return 0.0;
  uvec2 at = uvec2(ivec2(floor(q * exp2(9.0 - level)))) + uint(level) * 7919u;
  vec2 lean = vec2(hash21(at), hash21(at + 31337u)) - 0.5;
  float aim = dot(normalize(N + (alongU * lean.x + alongV * lean.y) * 1.6), H);
  return smoothstep(0.9985, 0.9998, aim) * (1.0 - smoothstep(3.0, 6.0, level));
}

void main() {
  if (uCut.z > 0.5 && dot(vWorldDir.xz, uCut.xy) > 0.70710678 * length(vWorldDir.xz)) discard;
  if (uWireframe > 0.5) {
    outColor = vec4(fromDisplay(vec3(0.45, 0.85, 1.0)), 0.35);
    return;
  }
  vec3 geomN = normalize(vNormal);
  float steep = 1.0 - clamp(dot(geomN, normalize(vWorldDir)), 0.0, 1.0);
  float wall = smoothstep(0.22, 0.45, steep);
  // Seen from above, a wall is only a few pixels wide: blurred, they do not run down it in stripes.
  // The color comes from a little higher up the wall, never from the sea below.
  vec2 uphill = vec2(dot(vTanU, normalize(vWorldDir)), dot(vTanV, normalize(vWorldDir)));
  vec2 from = clamp(vUV + wall * 4.0 / 256.0 * uphill / max(length(uphill), 1e-4), 0.002, 0.998);
  vec3 albedo = texture(uTex, from, 2.2 * wall).rgb;
  vec4 rockHere = texture(uRocks, from, 1.2 * wall);
  vec4 shore = uNatural > 0.5 && uSea > 0.5 ? texture(uShore, (vUV * 255.0 + 0.5) / 256.0) : vec4(0.0);
  // The map paints its floor in the color of water: under real water, the ground of the shore gives way to sand, then mud.
  if (uSea > 0.5 && uNatural > 0.5 && vHeight < 0.0) {
    float luma = dot(albedo, vec3(0.299, 0.587, 0.114)), under = -vHeight * 8000.0 / 0.034;
    float isIce = smoothstep(0.66, 0.82, luma) * smoothstep(-0.02, 0.05, albedo.b - albedo.r);
    vec3 bottom = mix(vec3(0.42, 0.40, 0.33), vec3(0.70, 0.65, 0.52), exp(-under / 12.0)) * (0.80 + 0.5 * luma);
    albedo = mix(albedo, bottom, (1.0 - isIce) * smoothstep(0.3, 2.5, under));
    albedo = mix(albedo, vec3(0.36, 0.33, 0.26), shore.r * (1.0 - isIce)); // silt around the mouth of a river
  }
  // Under the water of lakes & rivers (see water.js), what is painted blue is a bed of silt & gravel.
  if (uSea > 0.5 && uNatural > 0.5 && vHeight > 0.0) {
    // The blue of a neighbor that spreads over a bank or a wall is not water either.
    float wet = max(shore.r, smoothstep(0.03, 0.09, albedo.b - albedo.r) * (1.0 - smoothstep(0.72, 0.86, dot(albedo, vec3(0.299, 0.587, 0.114)))));
    albedo = mix(albedo, mix(vec3(0.36, 0.33, 0.26), vec3(0.62, 0.58, 0.46), shore.r * shore.a), wet);
  }
  vec3 radialN = normalize(vWorldDir);
  vec3 L = normalize(uLightDir);
  vec3 V = normalize(-vRelPos);
  float dist = length(vRelPos);

  // Blend smoothly from orbital radial normal to true 3D cliff/valley normal as camera gets close
  float closeT = 1.0 - smoothstep(0.002, 0.08, dist);
  float isLand = max(uSea, vHeight > 0.0 ? smoothstep(0.0, 0.0000023, vHeight) : smoothstep(0.0, 0.000145, -vHeight)); // solid ground, sea floor included
  Relief relief = Relief(geomN, 1.0, 1.0, 1.0);
  if (uSteep > 0.0) {
    relief = reliefAt(radialN, L);
    relief.sun = min(relief.sun, sunReaches(vRelPos, geomN));
    if (vHeight > 0.0) albedo *= mix(relief.shade, 1.0, closeT);
  }
  vec3 N = normalize(mix(radialN, relief.normal, closeT * isLand * (uSteep > 0.0 ? 1.0 : 0.88)));

  // Seen from close, meadows are duller & more yellow than the green of the map.
  float meadow = smoothstep(-0.01, 0.05, albedo.g - max(albedo.r, albedo.b)) * step(0.0, vHeight);
  albedo = mix(albedo, mix(vec3(dot(albedo, vec3(0.299, 0.587, 0.114))), albedo, 0.62) * vec3(1.16, 1.02, 0.86), meadow * closeT * step(1.0, uNatural));

  // Rocks & soils, from ~600 m down to a few centimeters
  float sky = 1.0;
  // Neither sand nor grass holds on what is drawn this steep.
  float bare = max(rockHere.a, smoothstep(0.32, 0.55, steep) * step(0.004, rockHere.r) * step(0.0, vHeight));
  float footprint = max(length(dFdx(vDetail)), length(dFdy(vDetail)));
  float dull = 0.75;
  // Snow tells itself by its color: on the ground, then on the rock
  const vec3 LUMA = vec3(0.299, 0.587, 0.114);
  float snow = smoothstep(0.62, 0.80, dot(albedo, LUMA)) * (1.0 - smoothstep(0.03, 0.12, albedo.r - albedo.b));
  float white = smoothstep(0.62, 0.80, dot(rockHere.rgb, LUMA)) * (1.0 - smoothstep(0.03, 0.12, rockHere.r - rockHere.b));
  float near = (1.0 - smoothstep(0.25, 0.9, footprint)) * isLand;
  if (near > 0.0) {
    float metres = 8000.0 / 0.034 * max(vHeight, 0.0);
    vec2 dx = dFdx(vDetail), dy = dFdy(vDetail);
    // Counted from a closer corner, see matter()
    vec2 fine = mod(uDetail, 16.0) + vUV * (uStep * 32768.0);

    // Walls are painted from the side, the rest from above
    vec3 alongU = normalize(vTanU - radialN * dot(vTanU, radialN)), alongV = normalize(vTanV - radialN * dot(vTanV, radialN));
    // Height counted from the beds, which carry the grain of the rock along in their folds & faults
    float level = metres - vTop;
    float up = level * uPerMetre;
    float upDx = dFdx(up), upDy = dFdy(up);
    vec3 side = vec3(abs(dot(geomN, alongU)), abs(dot(geomN, alongV)), abs(dot(geomN, radialN)) * 0.85);
    side = pow(side, vec3(5.0));
    side /= side.x + side.y + side.z;

    // Limits between rocks wander, and pieces of one are caught in the other: the two that weigh most here
    vec2 at = vDetail * uMatScale.y * 2.5;
    vec2 stray = vec2(softNoise(at) + 0.5 * softNoise(at * 4.7), softNoise(at + 37.0) + 0.5 * softNoise(at * 4.7 + 37.0)) - 0.75;
    vec2 cells = vec2(textureSize(uKinds, 0)), corner = clamp(from + stray * 3.0 / 256.0, 0.0, 0.9999) * cells - 0.5, part = fract(corner);
    int kind = 0, other = -1;
    float ours = 0.0, theirs = 0.0;
    for (int k = 0; k < 4; k++) {
      ivec2 to = ivec2(k & 1, k >> 1);
      int here = int(texelFetch(uKinds, clamp(ivec2(floor(corner)) + to, ivec2(0), ivec2(cells) - 1), 0).r);
      // Gravel does not hold on walls: what shows there is solid.
      if (isLoose(here) && wall > 0.3) here = 36;
      float w = abs(1.0 - float(to.x) - part.x) * abs(1.0 - float(to.y) - part.y);
      if (k == 0 || here == kind) { kind = here; ours += w; }
      else if (other < 0 || here == other) { other = here; theirs += w; }
    }
    if (theirs > ours) { int k = kind; kind = other; other = k; float w = ours; ours = theirs; theirs = w; }
    float beyond = theirs / max(ours + theirs, 1e-3); // up to a half
    if (beyond < 0.12) other = -1;

    // The point of the ground really seen through this pixel: from here on, "detail", "fine", "level" & "up" stand for it.
    float levelWidth = (abs(upDx) + abs(upDy)) / uPerMetre;
    int soil = isLoose(kind) ? kind : (meadow > 0.5 ? GRASS : (dot(albedo, vec3(0.3, 0.6, 0.1)) < 0.5 ? SOIL : -1));
    Sunk sunk = sinkIn(kind, vHeight > 0.0 ? soil : -1, side, bare, beyond, geomN, radialN, V, L, vec3(vDetail, up), fine, vec3(dx, upDx), vec3(dy, upDy));
    vec2 detail = vDetail + sunk.shift.xy;
    fine += sunk.shift.xy;
    up += sunk.shift.z;
    level += sunk.shift.z / uPerMetre;
    relief.sun *= sunk.sun;

    vec3 rockTone = vec3(1.0), rockBump = vec3(0.0);
    float rockHigh = 0.5, rockSky = 1.0, rockDull = 0.75;
    if (bare > 0.004) {
      rockTone = vec3(0.0);
      rockHigh = rockSky = rockDull = 0.0;
      // Sides that hardly count are left out, without a jump.
      vec3 part = max(side - 0.10, 0.0);
      part /= part.x + part.y + part.z;
      for (int k = 0; k < 3; k++) {
        float w = part[k];
        if (w <= 0.0) continue;
        vec2 q = k == 0 ? vec2(detail.y, up) : (k == 1 ? vec2(detail.x, up) : detail);
        vec2 close_ = k == 0 ? vec2(fine.y, up) : (k == 1 ? vec2(fine.x, up) : fine);
        vec2 qx = k == 0 ? vec2(dx.y, upDx) : (k == 1 ? vec2(dx.x, upDx) : dx);
        vec2 qy = k == 0 ? vec2(dy.y, upDy) : (k == 1 ? vec2(dy.x, upDy) : dy);
        vec3 tangent = k == 0 ? alongV : alongU, rise = k == 2 ? alongV : radialN;
        Matter m = Matter(vec3(0.0), 0.0, 0.0, vec2(0.0), 0.0);
        for (int n = 0; n < (other < 0 ? 1 : 2); n++) {
          Matter o = matter(n == 0 ? kind : other, q, qx, qy, close_, k == 2, true);
          float t = n == 0 ? 1.0 : smoothstep(-0.12, 0.12, (o.high - m.high) * 0.7 + beyond - 0.44);
          m = Matter(mix(m.tone, o.tone, t), mix(m.high, o.high, t), mix(m.sky, o.sky, t), mix(m.slope, o.slope, t), mix(m.dull, o.dull, t));
        }
        rockTone += m.tone * w;
        rockHigh += m.high * w;
        rockSky += m.sky * w;
        rockDull += m.dull * w;
        rockBump += (tangent * m.slope.x + rise * m.slope.y) * w;
      }
    }

    // Beds laid down by the simulation, on walls only: lying ground is the top of a single one.
    vec4 bed = vec4(0.0);
    float cut = smoothstep(0.17, 0.38, steep) * step(0.0, vHeight);
    int column = kind < 48 ? uBedRows[kind] : -1;
    if (column >= 0 && cut > 0.0 && bare > 0.004) {
      vec2 along = vec2(side.x > side.y ? detail.y : detail.x, up);
      // They swell & thin out along the wall, and their edges are ragged.
      float swell = (softNoise(vec2(along.x * 0.8 + 5.0, level * 0.021)) - 0.5) * 7.0
        + (softNoise(vec2(along.x * 5.0 + 9.0, level * 0.16)) - 0.5) * 0.9
        + (softNoise(vec2(along.x * 60.0, level * 1.7)) - 0.5) * 0.10 + (rockHigh - 0.5) * 0.06;
      // How far a pixel reaches across the beds, in cells of the column
      float reach = max(levelWidth * 1.15 / uBedCell, 1.0);
      float depth = (3200.0 - level + swell) / uBedCell;
      bed = bedsAt(column, depth, reach);
      // Slope of the wall: hard beds jut out, soft ones & joints are hollowed.
      float lip = (bedsAt(column, depth - reach, reach).z - bedsAt(column, depth + reach, reach).z);
      rockBump += radialN * clamp(lip, -0.6, 0.6) * 0.5 * cut;
      // Stains, lichens & fallen dust hide them here and there.
      cut *= 0.35 + 0.65 * smoothstep(0.25, 0.70, softNoise(along * 1.3 + 31.0));
    }
    float strata = 0.60 * bed.x * cut;
    vec3 stain = mix(vec3(1.0), vec3(1.0 + 0.10 * bed.y, 1.0, 1.0 - 0.12 * bed.y), cut);
    float gap = 0.34 * bed.w * cut;

    // What the ground is made of shows in its color.
    float luma = dot(albedo, LUMA), warm = albedo.r - albedo.b;
    float water = smoothstep(0.03, 0.10, albedo.b - albedo.r) * (1.0 - snow);
    float green = meadow * (1.0 - snow);
    float sandy = smoothstep(0.46, 0.58, luma) * smoothstep(0.16, 0.26, warm) * (1.0 - green) * (1.0 - smoothstep(0.05, 0.18, steep)) + step(vHeight, 0.0);
    sandy = clamp(max(max(sandy, snow), smoothstep(0.35, 0.75, shore.a) * (1.0 - smoothstep(0.1, 0.5, shore.r)) * smoothstep(0.30, 0.45, shore.b) * (1.0 - green)), 0.0, 1.0);
    vec3 tone = vec3(1.0), bump = vec3(0.0);
    float high = 0.5, open = 1.0, groundDull = 0.75;
    // Hidden under the rock, it is not worth its price.
    if (bare < 0.99) {
      tone = vec3(0.0);
      high = open = groundDull = 0.0;
      vec3 share = vec3(green, (1.0 - green) * (1.0 - sandy), (1.0 - green) * sandy);
      share = max(share - 0.02, 0.0);
      share /= share.x + share.y + share.z;
      float total = 0.0;
      for (int k = 0; k < 3; k++) {
        if (share[k] <= 0.0) continue;
        Matter m = matter(k == 0 ? GRASS : (k == 2 ? SAND : (isLoose(kind) ? kind : SOIL)), detail, dx, dy, fine, true, false);
        // What stands out hides the rest: sand fills the hollows between tufts, instead of fading into them.
        float w = share[k] * exp2(9.0 * (m.high - 0.5) * (1.0 - share[k]));
        total += w;
        tone += m.tone * w;
        high += m.high * w;
        open += m.sky * w;
        groundDull += m.dull * w;
        bump += (alongU * m.slope.x + alongV * m.slope.y) * w;
      }
      tone /= total; high /= total; open /= total; groundDull /= total; bump /= total;
      // Meadows dry up or stay lush, and soil changes, over tens to hundreds of meters.
      float broad = tileNoise(vDetail, 0.25) * 0.5 + tileNoise(vDetail, 1.0) * 0.3 + tileNoise(vDetail, 4.0) * 0.2 - 0.5;
      float damp = tileNoise(vDetail + 300.0, 0.5) * 0.6 + tileNoise(vDetail + 300.0, 8.0) * 0.4 - 0.5;
      tone *= mix(vec3(1.0), vec3(1.0 + 0.75 * broad, 1.0 + 0.36 * broad + 0.20 * damp, 1.0 + 0.20 * broad), green);
      tone *= mix(vec3(1.0 + 0.34 * damp) * vec3(1.0 + 0.16 * broad, 1.0, 1.0 - 0.18 * broad), vec3(1.0), max(green, snow));
      float calm = (1.0 - water) * (1.0 - 0.75 * snow) * (vHeight > 0.0 ? 1.0 : 0.5);
      tone = mix(vec3(1.0), tone, calm);
      bump *= calm;
      open = mix(1.0, open, calm);
    }

    // Soil & snow fill the hollows of the rock & lie on its ledges, and stones stick out of them.
    float edge = clamp((bare - 0.5) + (rockHigh - high) * 0.9 + clamp(dot(rockBump, radialN), -0.8, 0.4) * 0.6 + 0.5, 0.0, 1.0);
    float crisp = 1.0 - smoothstep(0.02, 0.25, footprint);
    float mixed = mix(bare, smoothstep(0.30, 0.70, edge) * smoothstep(0.0, 0.10, bare), crisp);
    bare = mix(mixed, 1.0, smoothstep(0.93, 1.0, bare));

    vec3 rock = rockHere.rgb * mix(rockTone, vec3(1.0), 0.7 * white) * stain * (1.0 + strata) * (1.0 - gap);
    float strength = near * uNatural;
    albedo *= mix(vec3(1.0), tone, strength);
    rockHere.rgb = mix(rockHere.rgb, rock, strength);
    // Slopes are laid on the surface that the relief already gives.
    vec3 grain = mix(bump, rockBump * (1.0 - 0.6 * white), bare) * near;
    grain -= N * dot(N, grain);
    // Where scales pile up into walls of their own, they would hide each other: slopes level off.
    N = normalize(N - grain / sqrt(1.0 + 0.12 * dot(grain, grain)));
    sky = mix(1.0, mix(open, rockSky, bare), near);
    dull = mix(dull, mix(groundDull, rockDull, bare), near);
  }
  snow = mix(snow, white, bare);
  albedo = mix(albedo, rockHere.rgb, bare);
  float space = fromSpace(dist);
  albedo = mix(albedo, texture(uSpace, vUV).rgb, space);

  // Crisp illumination combining macro sun + true 3D cliff/valley shading
  float ndl = max(dot(N, L), 0.0);
  // From close, warm sunlight against the blue light of the sky, which hollows see less of
  vec3 ambient = mix(vec3(0.36, 0.34, 0.30), vec3(0.50, 0.55, 0.62), 0.5 + 0.5 * dot(N, radialN)) * sky;
  vec3 sunlit = ambient + vec3(1.02, 0.93, 0.80) * ndl * mix(1.0, sky, 0.4);
  if (uSteep > 0.0) {
    // In shade, the blue light of the sky, brighter on the side of the sun, & what the ground around sends back
    float rise = dot(N, radialN), facing = dot(N, normalize(L - radialN * dot(L, radialN)));
    vec3 shade = vec3(0.57, 0.65, 0.77) * relief.sky * (0.66 + 0.34 * rise + 0.24 * facing) + vec3(0.42, 0.385, 0.34) * (1.0 - 0.8 * relief.sky) * (1.0 - 0.4 * rise);
    sunlit = shade * sky * mix(0.8, 1.0, sky) + vec3(1.06, 0.945, 0.78) * ndl * relief.sun * mix(1.0, sky, 0.5);
  }
  vec3 diff = mix(vec3(0.54 + 0.52 * ndl), sunlit, closeT * isLand);

  diff *= 1.0 + 0.22 * space;

  // Realistic soft ocean sun specular sheen
  float isWater = (1.0 - isLand) * (1.0 - uSea);
  vec3 H = normalize(L + V);
  float spec = pow(max(dot(radialN, H), 0.0), 22.0) * isWater * (0.20 + 0.14 * uAtmoStrength);
  vec3 waterSheen = vec3(0.42, 0.66, 0.94) * spec;

  // Sunlit ground nears white without reaching it: bright rocks & snow keep their relief.
  vec3 lit = albedo * diff;
  if (uNatural == 1.0) {
    Ground g;
    g.matte = toLinear(albedo);
    // Colors painted for a map are a little too vivid for real stone.
    g.matte = mix(vec3(dot(g.matte, vec3(0.2126, 0.7152, 0.0722))), g.matte, mix(1.0, 0.78, bare * near)) * mix(vec3(1.0), 1.4 / (1.0 + 1.2 * g.matte), bare * (1.0 - snow));
    g.normal = N;
    g.open = clamp(sky, 0.0, 1.0);
    g.soft = max(snow, 0.35 * meadow * (1.0 - bare));
    g.shine = mix(0.04, 0.018, snow);
    g.dull = mix(dull, 0.45, snow);
    // The swash wets a strip of the shore, lakes & rivers their banks: water fills the grain, which darkens & shines.
    // It dries up little by little: a mirror where the last wave went, then dark sand, then a ragged edge.
    float above = vHeight * 8000.0 / 0.034 + 0.30 * (tileNoise(vDetail, 16.0) - 0.5) + 0.22 * (tileNoise(vDetail, 64.0) - 0.5) + 0.5 * (tileNoise(vDetail, 4.0) - 0.5);
    float damp = uSea * (1.0 - smoothstep(0.35, 1.5, above)), sheen = uSea * (1.0 - smoothstep(0.10, 0.62, above));
    float bank = smoothstep(0.05, 0.6, shore.r) * (1.0 - smoothstep(0.1, 0.3, steep));
    float soaked = max(damp, bank) * (1.0 - snow) * near;
    g.matte *= mix(vec3(1.0), 0.45 + 0.6 * g.matte, soaked);
    g.dull = mix(g.dull, 0.02 + 0.25 * g.dull, max(sheen, bank) * (1.0 - snow) * near);
    g.dull = mix(g.dull, 0.6 * g.dull, soaked);
    // Normals that change within a pixel blur the reflection too, or it would flicker (Kaplanyan 2016).
    vec3 nx = dFdx(N), ny = dFdy(N);
    g.dull = clamp(g.dull + min(0.5 * (dot(nx, nx) + dot(ny, ny)), 0.2), 0.0, 1.0);
    // Soft shadows go into the first share, occlusion into the second one.
    // A wall sees half of the sky at most, which skyLight knows already.
    float sunShare = relief.sun, skyShare = min(relief.sky / (0.5 + 0.5 * dot(relief.normal, radialN)), 1.0);
    // From space, the sun stands behind the camera, unless the axis is shown with its real nights.
    vec3 sunDir = normalize(mix(L, V, 0.65 * (1.0 - closeT) * (1.0 - uNight)));
    vec3 light = lightOn(g, relief.normal, radialN, V, sunDir, sunShare, skyShare, ambientOpen(vRelPos, skyShare));
    if (snow > 0.5 && footprint * uMatScale.x < 0.016) {
      float x = uMatScale.x * 8.0;
      light += sunLight(radialN, L) * sunShare * 12.0 * snow * glitter((mod(uDetail, 16.0) + vUV * (uStep * 32768.0)) * x, footprint * x, N, normalize(L + V), normalize(vFlatU), normalize(vFlatV));
    }
    lit = toDisplay(film(light));
  }
  if (uNatural < 1.0) {
    float knee = uSteep > 0.0 ? mix(0.62, 0.55, closeT) : 0.62;
    vec3 over = max(lit - knee, 0.0);
    lit = min(lit, vec3(knee)) + (1.0 - knee) * (1.0 - exp(-over / mix(0.38, 0.54, (0.62 - knee) / 0.07)));
  }
  vec3 col = lit + waterSheen;

  // The light of the physical map already knows the night.
  col *= mix(1.0, 0.10 + 0.90 * smoothstep(-0.12, 0.22, dot(radialN, L)), uNatural < 1.0 ? uNight : 0.0);
  outColor = vec4(fromDisplay(col), 1.0);
}`;

function compileShader(type, src) {
  const s = gl.createShader(type);
  gl.shaderSource(s, src);
  gl.compileShader(s);
  if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
    throw new Error(gl.getShaderInfoLog(s));
  }
  return s;
}

function linkProgram(vs, fs, names) {
  const p = gl.createProgram();
  gl.attachShader(p, compileShader(gl.VERTEX_SHADER, vs));
  gl.attachShader(p, compileShader(gl.FRAGMENT_SHADER, fs));
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p));
  return { program: p, loc: Object.fromEntries(names.map((n) => [n, gl.getUniformLocation(p, n)])) };
}

const program = gl.createProgram();
gl.attachShader(program, compileShader(gl.VERTEX_SHADER, VS_SRC));
gl.attachShader(program, compileShader(gl.FRAGMENT_SHADER, FS_SRC));
gl.linkProgram(program);

const loc = {
  uViewProjRot: gl.getUniformLocation(program, "uViewProjRot"),
  uCamPos: gl.getUniformLocation(program, "uCamPos"),
  uFace: gl.getUniformLocation(program, "uFace"),
  uOrigin: gl.getUniformLocation(program, "uOrigin"),
  uCenter: gl.getUniformLocation(program, "uCenter"),
  uFromCam: gl.getUniformLocation(program, "uFromCam"),
  uStep: gl.getUniformLocation(program, "uStep"),
  uReliefScale: gl.getUniformLocation(program, "uReliefScale"),
  uDetail: gl.getUniformLocation(program, "uDetail"),
  uNight: gl.getUniformLocation(program, "uNight"),
  uCut: gl.getUniformLocation(program, "uCut"),
  uColumns: gl.getUniformLocation(program, "uColumns"),
  uBedRows: gl.getUniformLocation(program, "uBedRows"),
  uBedCell: gl.getUniformLocation(program, "uBedCell"),
  uPerMetre: gl.getUniformLocation(program, "uPerMetre"),
  uCellM: gl.getUniformLocation(program, "uCellM"),
  uMatLarge: gl.getUniformLocation(program, "uMatLarge"),
  uKinds: gl.getUniformLocation(program, "uKinds"),
  uSpace: gl.getUniformLocation(program, "uSpace"),
  uShore: gl.getUniformLocation(program, "uShore"),
  uSatellite: gl.getUniformLocation(program, "uSatellite"),
  uRocks: gl.getUniformLocation(program, "uRocks"),
  uMatColor: gl.getUniformLocation(program, "uMatColor"),
  uMatShape: gl.getUniformLocation(program, "uMatShape"),
  uMatMean: gl.getUniformLocation(program, "uMatMean"),
  uMatDull: gl.getUniformLocation(program, "uMatDull"),
  uMatScale: gl.getUniformLocation(program, "uMatScale"),
  uNatural: gl.getUniformLocation(program, "uNatural"),
  uTex: gl.getUniformLocation(program, "uTex"),
  uLightDir: gl.getUniformLocation(program, "uLightDir"),
  uWireframe: gl.getUniformLocation(program, "uWireframe"),
  uAtmoStrength: gl.getUniformLocation(program, "uAtmoStrength"),
  uSea: gl.getUniformLocation(program, "uSea"),
  uLight: gl.getUniformLocation(program, "uLight"),
  uSteep: gl.getUniformLocation(program, "uSteep"),
  uLifted: gl.getUniformLocation(program, "uLifted"),
  uLift: gl.getUniformLocation(program, "uLift"),
  uLiftFine: gl.getUniformLocation(program, "uLiftFine"),
  uGround: gl.getUniformLocation(program, "uGround"),
  uMetre: gl.getUniformLocation(program, "uMetre"),
  uSpacing: gl.getUniformLocation(program, "uSpacing"),
  uDeep: gl.getUniformLocation(program, "uDeep"),
  uMesh: gl.getUniformLocation(program, "uMesh"),
};

// ---------------- Moving waves ----------------
// Four square patterns that repeat without a seam, drawn again at each frame: swell, waves, ripples, and
// soft blotches for gusts & foam. Each is a sum of sines that travel as fast as real waves of their
// length. They hold the slope, the height & the squared slope: the mipmaps of the latter tell how rough
// the water is where its waves are too small to be seen.
const WAVE_RES = 256, WAVE_COUNT = 44;
const waves = (() => {
  const isFloat = gl.getExtension("EXT_color_buffer_float") || gl.getExtension("EXT_color_buffer_half_float");
  const { program, loc } = linkProgram(`#version 300 es
void main() { gl_Position = vec4(vec2(gl_VertexID & 1, gl_VertexID >> 1) * 4.0 - 1.0, 0.0, 1.0); }`, `#version 300 es
precision highp float;
uniform vec4 uSines[${WAVE_COUNT}]; // waves across & along the pattern, slope, phase
uniform float uHeight;
out vec4 outColor;
void main() {
  vec2 p = gl_FragCoord.xy * (6.2831853 / ${WAVE_RES}.0), slope = vec2(0.0);
  float high = 0.0;
  for (int i = 0; i < ${WAVE_COUNT}; i++) {
    vec4 s = uSines[i];
    float at = dot(s.xy, p) + s.w, k = length(s.xy);
    slope += s.xy / k * s.z * cos(at);
    high += s.z / k * sin(at);
  }
  outColor = vec4(slope * 0.5 + 0.5, high * uHeight * 0.5 + 0.5, min(dot(slope, slope), 1.0));
}`, ["uSines", "uHeight"]);

  // Always the same sea: a small generator instead of Math.random
  let seed = 20261;
  const random = () => (seed = (seed * 48271) % 2147483647) / 2147483647;
  const bell = () => (random() + random() + random() - 1.5) * 1.15;
  // Waves in the pattern, mean squared slope, and spread around the wind (radians)
  const layers = [[3, 22, 0.007, 0.55], [3, 26, 0.013, 0.8], [3, 28, 0.016, 1.1], [1, 5, 0.02, 9]].map(([from, to, steep, spread]) => {
    const sines = [];
    while (sines.length < WAVE_COUNT) {
      const k = from * (to / from) ** random(), angle = 0.6 + spread * bell();
      const x = Math.round(k * Math.cos(angle)), y = Math.round(k * Math.sin(angle));
      if (x || y) sines.push({ x, y, k: Math.hypot(x, y), slope: 0.6 + 0.8 * random(), phase: 2 * Math.PI * random() });
    }
    const norm = Math.sqrt((2 * steep) / sines.reduce((sum, s) => sum + s.slope ** 2, 0));
    for (const s of sines) s.slope *= norm;
    const height = 0.36 / Math.sqrt(sines.reduce((sum, s) => sum + (s.slope / s.k) ** 2 / 2, 0));
    return { sines, height };
  });

  const texture = gl.createTexture();
  gl.activeTexture(gl.TEXTURE7);
  gl.bindTexture(gl.TEXTURE_2D_ARRAY, texture);
  gl.texStorage3D(gl.TEXTURE_2D_ARRAY, Math.log2(WAVE_RES) + 1, isFloat ? gl.RGBA16F : gl.RGBA8, WAVE_RES, WAVE_RES, layers.length);
  gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
  gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  if (anisoExt) gl.texParameterf(gl.TEXTURE_2D_ARRAY, anisoExt.TEXTURE_MAX_ANISOTROPY_EXT, Math.min(4, maxAniso));
  const frames = layers.map((_, i) => {
    const frame = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, frame);
    gl.framebufferTextureLayer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, texture, 0, i);
    return frame;
  });
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  gl.activeTexture(gl.TEXTURE0);
  return { program, loc, layers, frames, texture, vao: gl.createVertexArray(), data: new Float32Array(WAVE_COUNT * 4) };
})();

// `sizes` are those of the first three patterns on the ground (m).
function updateWaves(time, sizes) {
  gl.useProgram(waves.program);
  gl.bindVertexArray(waves.vao);
  gl.viewport(0, 0, WAVE_RES, WAVE_RES);
  gl.disable(gl.DEPTH_TEST);
  gl.disable(gl.CULL_FACE);
  waves.layers.forEach(({ sines, height }, layer) => {
    sines.forEach((s, i) => {
      // Waves in deep water; blotches just change shape slowly.
      const speed = layer < 3 ? Math.sqrt((9.81 * 2 * Math.PI * s.k) / sizes[layer]) : 0.12 * s.k * (i % 2 ? 1 : -1);
      waves.data.set([s.x, s.y, s.slope, (s.phase - speed * time) % (2 * Math.PI)], i * 4);
    });
    gl.uniform4fv(waves.loc.uSines, waves.data);
    gl.uniform1f(waves.loc.uHeight, height);
    gl.bindFramebuffer(gl.FRAMEBUFFER, waves.frames[layer]);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  });
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  gl.activeTexture(gl.TEXTURE7);
  gl.bindTexture(gl.TEXTURE_2D_ARRAY, waves.texture);
  gl.generateMipmap(gl.TEXTURE_2D_ARRAY);
  gl.activeTexture(gl.TEXTURE0);
}

const materials = paintMaterials(gl, anisoExt);
// Beds of the rocks of this world, as the server laid them down. Each column takes 32 rows of the
// texture: its cells, then their means by 2, 4, 8... so that far walls show an even tone.
const beds = { version: 0, cell: 0, rows: new Int32Array(48).fill(-1), texture: gl.createTexture() };
gl.bindTexture(gl.TEXTURE_2D, beds.texture);
gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([128, 128, 128, 0]));

async function loadBeds() {
  const asked = (beds.asked = {});
  beds.version = state.version;
  try {
    const res = await fetch("/api/strata");
    if (!res.ok) throw new Error("strata");
    const buf = await res.arrayBuffer();
    const [count, cells] = new Uint32Array(buf, 0, 2);
    if (cells !== BED_CELLS || beds.asked !== asked) return;
    const rows = new Int32Array(48).fill(-1);
    new Uint32Array(buf, 12, count).forEach((rock, i) => { if (rock < 48) rows[rock] = i; });
    const all = new Uint8Array(count * 2 * BED_CELLS * 4);
    for (let c = 0; c < count; c++) {
      const own = all.subarray(c * 2 * BED_CELLS * 4, (c + 1) * 2 * BED_CELLS * 4);
      own.set(new Uint8Array(buf, 12 + count * 4 + c * cells * 4, cells * 4));
      // In fractions until written, for tones would drift by a unit at each step
      let fine = Float32Array.from(own.subarray(0, cells * 4));
      for (let n = cells / 2, at = cells; n >= 1; at += n, n /= 2) {
        const half = new Float32Array(n * 4);
        for (let i = 0; i < n * 4; i++) {
          const j = (i >> 2) * 8 + (i & 3);
          half[i] = (fine[j] + fine[j + 4]) / 2;
          own[at * 4 + i] = Math.round(half[i]);
        }
        fine = half;
      }
    }
    gl.activeTexture(gl.TEXTURE6);
    gl.bindTexture(gl.TEXTURE_2D, beds.texture);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, BED_WIDTH, (count * 2 * BED_CELLS) / BED_WIDTH, 0, gl.RGBA, gl.UNSIGNED_BYTE, all);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    Object.assign(beds, { rows, cell: new Float32Array(buf, 8, 1)[0] });
  } catch {
    // Walls stay plain; the next world asks again.
  }
}

// Stands in for the rocks of the tiles that carry none
const noRocks = gl.createTexture();
gl.bindTexture(gl.TEXTURE_2D, noRocks);
gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
const kindTexture = (res, kinds) => {
  const tex = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8UI, res, res, 0, gl.RED_INTEGER, gl.UNSIGNED_BYTE, kinds);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
  return tex;
};
const noKinds = kindTexture(1, new Uint8Array([GRASS_LAYER + 1]));

// ---------------- Phase 2: 3D Spherical Wind Streamlines Overlay ----------------
const WIND_VS_SRC = `#version 300 es
precision highp float;

layout(location = 0) in vec3 aPos;
layout(location = 1) in float aAlpha;
layout(location = 2) in float aSpeed;

uniform mat4 uViewProjRot;
uniform vec3 uCamPos;

uniform float uSpeedMax;

out float vAlpha;
out float vSpeed;

void main() {
  vAlpha = aAlpha;
  vSpeed = aSpeed / uSpeedMax;
  gl_Position = uViewProjRot * vec4(aPos - uCamPos, 1.0);
}`;

const WIND_FS_SRC = `#version 300 es
precision highp float;

in float vAlpha;
in float vSpeed;

out vec4 outColor;
${LIGHT_GLSL}

void main() {
  float s = clamp(vSpeed, 0.0, 1.0);
  vec3 cLow = vec3(0.55, 0.88, 1.0);
  vec3 cMid = vec3(0.98, 0.96, 0.65);
  vec3 cHigh = vec3(1.0, 0.45, 0.55);
  vec3 col = s < 0.55 ? mix(cLow, cMid, s / 0.55) : mix(cMid, cHigh, (s - 0.55) / 0.45);
  outColor = vec4(fromDisplay(col), vAlpha * (0.35 + 0.55 * s));
}`;

const windProgram = gl.createProgram();
gl.attachShader(windProgram, compileShader(gl.VERTEX_SHADER, WIND_VS_SRC));
gl.attachShader(windProgram, compileShader(gl.FRAGMENT_SHADER, WIND_FS_SRC));
gl.linkProgram(windProgram);

const windLoc = {
  uViewProjRot: gl.getUniformLocation(windProgram, "uViewProjRot"),
  uCamPos: gl.getUniformLocation(windProgram, "uCamPos"),
  uSpeedMax: gl.getUniformLocation(windProgram, "uSpeedMax"),
};

const WIND_PARTICLE_COUNT = 1600;
const WIND_TRAIL_SEGS = 4; // 4 segments = 8 vertices per particle
const newParticles = (count) => Array.from({ length: count }, () => {
  const z = Math.random() * 2 - 1;
  const lon = Math.random() * Math.PI * 2 - Math.PI;
  const lat = Math.asin(z);
  const trail = [];
  const cl = Math.cos(lat), sl = Math.sin(lat);
  const p0 = [cl * Math.cos(lon), sl, cl * Math.sin(lon)];
  for (let k = 0; k <= WIND_TRAIL_SEGS; k++) trail.push(p0.slice());
  return { lat, lon, age: Math.floor(Math.random() * 90), maxAge: 65 + Math.floor(Math.random() * 55), speed: 0, trail };
});

// Winds & ocean currents share the same animated streamlines.
// `pace` turns a speed in m/s into a displayed pace: currents are ~50x slower than winds, and
// compressed so that slow gyres stay visible next to fast boundary currents.
const FLOWS = {
  wind: {
    field: () => state.windField,
    particles: newParticles(WIND_PARTICLE_COUNT),
    pace: (speed) => speed,
    minSpeed: 0.35,
    maxSpeed: 20.0,
    altitude: (reliefExag) => Math.max(0.006, reliefExag * 0.040 + 0.005),
  },
  current: {
    field: () => state.currentField,
    particles: newParticles(WIND_PARTICLE_COUNT * 2),
    pace: (speed) => 9.0 * Math.sqrt(speed),
    minSpeed: 0.025,
    maxSpeed: 0.45,
    altitude: () => 0.0015,
  },
};

const windVertData = new Float32Array(WIND_PARTICLE_COUNT * 2 * WIND_TRAIL_SEGS * 2 * 5); // x,y,z,alpha,speed
const windVao = gl.createVertexArray();
gl.bindVertexArray(windVao);
const windVbo = gl.createBuffer();
gl.bindBuffer(gl.ARRAY_BUFFER, windVbo);
gl.bufferData(gl.ARRAY_BUFFER, windVertData.byteLength, gl.DYNAMIC_DRAW);
gl.enableVertexAttribArray(0);
gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 20, 0);
gl.enableVertexAttribArray(1);
gl.vertexAttribPointer(1, 1, gl.FLOAT, false, 20, 12);
gl.enableVertexAttribArray(2);
gl.vertexAttribPointer(2, 1, gl.FLOAT, false, 20, 16);

function sampleFlowField(wf, lat, lon) {
  if (!wf) return [0, 0];
  const u = ((lon + Math.PI) / (2 * Math.PI)) * wf.w - 0.5;
  const v = ((Math.PI * 0.5 - lat) / Math.PI) * wf.h - 0.5;
  const x0 = ((Math.floor(u) % wf.w) + wf.w) % wf.w;
  const x1 = (x0 + 1) % wf.w;
  const y0 = Math.max(0, Math.min(wf.h - 1, Math.floor(v)));
  const y1 = Math.max(0, Math.min(wf.h - 1, y0 + 1));
  const fx = u - Math.floor(u);
  const fy = Math.max(0, Math.min(1, v - Math.floor(v)));

  const i00 = (y0 * wf.w + x0) * 2;
  const i10 = (y0 * wf.w + x1) * 2;
  const i01 = (y1 * wf.w + x0) * 2;
  const i11 = (y1 * wf.w + x1) * 2;
  const d = wf.data;
  const ue = (d[i00] * (1 - fx) + d[i10] * fx) * (1 - fy) + (d[i01] * (1 - fx) + d[i11] * fx) * fy;
  const vn = (d[i00 + 1] * (1 - fx) + d[i10 + 1] * fx) * (1 - fy) + (d[i01 + 1] * (1 - fx) + d[i11 + 1] * fx) * fy;
  return [ue, vn];
}

function respawnWindParticle(pt) {
  const z = Math.random() * 2 - 1;
  pt.lat = Math.asin(z);
  pt.lon = Math.random() * Math.PI * 2 - Math.PI;
  pt.age = 0;
  pt.maxAge = 65 + Math.floor(Math.random() * 55);
  const cl = Math.cos(pt.lat), sl = Math.sin(pt.lat);
  const p = [cl * Math.cos(pt.lon), sl, cl * Math.sin(pt.lon)];
  for (let k = 0; k <= WIND_TRAIL_SEGS; k++) {
    pt.trail[k][0] = p[0]; pt.trail[k][1] = p[1]; pt.trail[k][2] = p[2];
  }
}

function stepAndDrawStreamlines(flow, viewProjRot, cam, reliefExag) {
  const field = flow.field();
  if (!field) return;
  const rAlt = 1.0 + flow.altitude(reliefExag);
  const dt = 0.0012;
  let off = 0;

  for (const pt of flow.particles) {
    pt.age++;
    const [ue, vn] = sampleFlowField(field, pt.lat, pt.lon);
    const spd = Math.hypot(ue, vn);
    pt.speed = spd;

    if (pt.age > pt.maxAge || spd < flow.minSpeed || Math.abs(pt.lat) > 1.52) {
      respawnWindParticle(pt);
    } else {
      const cosLat = Math.max(0.12, Math.cos(pt.lat));
      const step = (dt * flow.pace(spd)) / spd;
      pt.lat = Math.max(-1.53, Math.min(1.53, pt.lat + vn * step));
      pt.lon += (ue * step) / cosLat;
      if (pt.lon > Math.PI) pt.lon -= 2 * Math.PI;
      if (pt.lon < -Math.PI) pt.lon += 2 * Math.PI;

      for (let k = WIND_TRAIL_SEGS; k > 0; k--) {
        pt.trail[k][0] = pt.trail[k - 1][0];
        pt.trail[k][1] = pt.trail[k - 1][1];
        pt.trail[k][2] = pt.trail[k - 1][2];
      }
      const cl = Math.cos(pt.lat), sl = Math.sin(pt.lat);
      pt.trail[0][0] = cl * Math.cos(pt.lon);
      pt.trail[0][1] = sl;
      pt.trail[0][2] = cl * Math.sin(pt.lon);
    }

    const lifeFade = Math.sin((pt.age / pt.maxAge) * Math.PI);
    for (let k = 0; k < WIND_TRAIL_SEGS; k++) {
      const a0 = (1.0 - k / WIND_TRAIL_SEGS) * lifeFade;
      const a1 = (1.0 - (k + 1) / WIND_TRAIL_SEGS) * lifeFade;
      const p0 = pt.trail[k];
      const p1 = pt.trail[k + 1];
      windVertData[off++] = p0[0] * rAlt;
      windVertData[off++] = p0[1] * rAlt;
      windVertData[off++] = p0[2] * rAlt;
      windVertData[off++] = a0;
      windVertData[off++] = pt.speed;

      windVertData[off++] = p1[0] * rAlt;
      windVertData[off++] = p1[1] * rAlt;
      windVertData[off++] = p1[2] * rAlt;
      windVertData[off++] = a1;
      windVertData[off++] = pt.speed;
    }
  }

  gl.useProgram(windProgram);
  gl.bindVertexArray(windVao);
  gl.bindBuffer(gl.ARRAY_BUFFER, windVbo);
  gl.bufferSubData(gl.ARRAY_BUFFER, 0, windVertData, 0, off);
  gl.uniformMatrix4fv(windLoc.uViewProjRot, false, viewProjRot);
  gl.uniform1f(windLoc.uSpeedMax, flow.maxSpeed);
  gl.uniform3f(windLoc.uCamPos, cam.camPos[0], cam.camPos[1], cam.camPos[2]);
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
  gl.depthMask(false);
  gl.drawArrays(gl.LINES, 0, off / 5);
  gl.depthMask(true);
  gl.disable(gl.BLEND);
}

async function fetchFlowField(name) {
  try {
    const res = await fetch(`/api/${name}-field?v=${state.version}`);
    if (!res.ok) return;
    const buf = await res.arrayBuffer();
    const view = new DataView(buf);
    const w = view.getUint32(0, true);
    const h = view.getUint32(4, true);
    const data = new Float32Array(buf, 8, w * h * 2);
    state[`${name}Field`] = { w, h, data };
  } catch (_) {}
}

function fetchFlowFields() {
  fetchFlowField("wind");
  fetchFlowField("current");
}

// ---------------- Static Shared Patch Grid (65x65 + 4 border skirts + 2 inner ones) ----------------
// A tile is drawn whole, or by quadrants & sixteenths where more detailed tiles are still missing.
function buildPatchGridGeometry() {
  const N = TILE_MESH_RES;
  const baseVerts = N * N;
  const H = (N - 1) / 2;
  // Total vertices: main grid + skirts along 5 lines each way (edges, quarters & middle)
  const totalVerts = baseVerts + 10 * N;
  const uvs = new Float32Array(totalVerts * 2);
  const skirts = new Float32Array(totalVerts);
  const heightMapIdx = new Uint16Array(totalVerts);

  let vi = 0;
  for (let y = 0; y < N; y++) {
    for (let x = 0; x < N; x++) {
      uvs[vi * 2] = x / (N - 1);
      uvs[vi * 2 + 1] = y / (N - 1);
      skirts[vi] = 0.0;
      heightMapIdx[vi] = y * N + x;
      vi++;
    }
  }

  // Skirt vertices along the 4 edges (bottom, top, left, right)
  const skirtStart = { bottom: vi, top: vi + N, left: vi + 2 * N, right: vi + 3 * N, midY: vi + 4 * N, midX: vi + 5 * N, inner: vi + 6 * N };
  for (let x = 0; x < N; x++) {
    const src = x;
    uvs[vi * 2] = x / (N - 1); uvs[vi * 2 + 1] = 0; skirts[vi] = 1.0; heightMapIdx[vi] = src; vi++;
  }
  for (let x = 0; x < N; x++) {
    const src = (N - 1) * N + x;
    uvs[vi * 2] = x / (N - 1); uvs[vi * 2 + 1] = 1; skirts[vi] = 1.0; heightMapIdx[vi] = src; vi++;
  }
  for (let y = 0; y < N; y++) {
    const src = y * N;
    uvs[vi * 2] = 0; uvs[vi * 2 + 1] = y / (N - 1); skirts[vi] = 1.0; heightMapIdx[vi] = src; vi++;
  }
  for (let y = 0; y < N; y++) {
    const src = y * N + (N - 1);
    uvs[vi * 2] = 1; uvs[vi * 2 + 1] = y / (N - 1); skirts[vi] = 1.0; heightMapIdx[vi] = src; vi++;
  }
  for (let x = 0; x < N; x++) {
    uvs[vi * 2] = x / (N - 1); uvs[vi * 2 + 1] = 0.5; skirts[vi] = 1.0; heightMapIdx[vi] = H * N + x; vi++;
  }
  for (let y = 0; y < N; y++) {
    uvs[vi * 2] = 0.5; uvs[vi * 2 + 1] = y / (N - 1); skirts[vi] = 1.0; heightMapIdx[vi] = y * N + H; vi++;
  }
  for (const at of [H / 2, H + H / 2]) {
    for (let x = 0; x < N; x++) {
      uvs[vi * 2] = x / (N - 1); uvs[vi * 2 + 1] = at / (N - 1); skirts[vi] = 1.0; heightMapIdx[vi] = at * N + x; vi++;
    }
    for (let y = 0; y < N; y++) {
      uvs[vi * 2] = at / (N - 1); uvs[vi * 2 + 1] = y / (N - 1); skirts[vi] = 1.0; heightMapIdx[vi] = y * N + at; vi++;
    }
  }
  // Skirts of the horizontal & vertical lines, every quarter of the tile
  const rowSkirt = [skirtStart.bottom, skirtStart.inner, skirtStart.midY, skirtStart.inner + 2 * N, skirtStart.top];
  const colSkirt = [skirtStart.left, skirtStart.inner + N, skirtStart.midX, skirtStart.inner + 3 * N, skirtStart.right];

  const indices = [];
  // Triangles of the tile & of its parts, from one vertex in `s` each way
  const buildTriangles = (s) => {
    // Grid triangles (CCW) of the square (qx, qy) of `size` quads
    const pushSurface = (qx, qy, size) => {
      for (let y = qy * size; y < (qy + 1) * size; y += s) {
        for (let x = qx * size; x < (qx + 1) * size; x += s) {
          const a = y * N + x, b = a + s, c = a + s * N, d = c + s;
          indices.push(a, b, d, a, d, c);
        }
      }
    };
    // A square of the tile, with its four skirts (CCW outward)
    const buildPart = (qx, qy, size) => {
      const start = indices.length;
      pushSurface(qx, qy, size);
      const surfaceCount = indices.length - start;
      const y0 = qy * size, y1 = y0 + size, x0 = qx * size, x1 = x0 + size;
      const line = (at) => at / (H / 2);
      const bottom = rowSkirt[line(y0)], top = rowSkirt[line(y1)];
      const left = colSkirt[line(x0)], right = colSkirt[line(x1)];
      for (let i = 0; i < size; i += s) {
        const x = x0 + i, y = y0 + i;
        let a = y0 * N + x, k = bottom + x;
        indices.push(a, k, k + s, a, k + s, a + s);
        a = y1 * N + x; k = top + x;
        indices.push(a, a + s, k + s, a, k + s, k);
        a = y * N + x0; k = left + y;
        indices.push(a, a + s * N, k + s, a, k + s, k);
        a = y * N + x1; k = right + y;
        indices.push(a, k, k + s, a, k + s, a + s * N);
      }
      // Which sixteenths of the tile it covers, one bit each
      let cells = 0;
      for (let y = y0 / (H / 2); y < y1 / (H / 2); y++) for (let x = x0 / (H / 2); x < x1 / (H / 2); x++) cells |= 1 << (y * 4 + x);
      return { offset: start * 2, surfaceCount, count: indices.length - start, cells };
    };
    return {
      ...buildPart(0, 0, 2 * H),
      quadrants: Array.from({ length: 4 }, (_, q) => buildPart(q & 1, q >> 1, H)),
      sixteenths: Array.from({ length: 16 }, (_, q) => buildPart(q & 3, q >> 2, H / 2)),
    };
  };
  // Seen from afar, half of the vertices each way are enough.
  const thin = buildTriangles(2), dense = buildTriangles(1);

  const vao = gl.createVertexArray();
  gl.bindVertexArray(vao);

  const uvBuf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, uvBuf);
  gl.bufferData(gl.ARRAY_BUFFER, uvs, gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);

  const skirtBuf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, skirtBuf);
  gl.bufferData(gl.ARRAY_BUFFER, skirts, gl.STATIC_DRAW);
  gl.enableVertexAttribArray(1);
  gl.vertexAttribPointer(1, 1, gl.FLOAT, false, 0, 0);

  const idxBuf = gl.createBuffer();
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, idxBuf);
  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array(indices), gl.STATIC_DRAW);

  return { vao, ...thin, dense, indexCount: thin.count, surfaceIndexCount: thin.surfaceCount, totalVerts, heightMapIdx };
}

const patchGrid = buildPatchGridGeometry();

// ---------------- Math Helpers ----------------
function cubeToSphere(face, u, v) {
  let x, y, z;
  if (face === 0) { x = 1; y = v; z = -u; }
  else if (face === 1) { x = -1; y = v; z = u; }
  else if (face === 2) { x = u; y = 1; z = -v; }
  else if (face === 3) { x = u; y = -1; z = v; }
  else if (face === 4) { x = u; y = v; z = 1; }
  else { x = -u; y = v; z = -1; }
  const inv = 1 / Math.hypot(x, y, z);
  return [x * inv, y * inv, z * inv];
}

function mat4Mul(a, b) {
  const o = new Float32Array(16);
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) {
      o[c * 4 + r] =
        a[0 * 4 + r] * b[c * 4 + 0] +
        a[1 * 4 + r] * b[c * 4 + 1] +
        a[2 * 4 + r] * b[c * 4 + 2] +
        a[3 * 4 + r] * b[c * 4 + 3];
    }
  }
  return o;
}

function mat4Perspective(fovRad, aspect, near, far) {
  const f = 1.0 / Math.tan(fovRad * 0.5);
  const nf = 1.0 / (near - far);
  const o = new Float32Array(16);
  o[0] = f / aspect;
  o[5] = f;
  o[10] = (far + near) * nf;
  o[11] = -1;
  o[14] = 2 * far * near * nf;
  return o;
}

function sphereToCube(v) {
  const [x, y, z] = v;
  const ax = Math.abs(x), ay = Math.abs(y), az = Math.abs(z);
  if (ax >= ay && ax >= az) {
    if (x >= 0) return { face: 0, u: -z / ax, v: y / ax };
    return { face: 1, u: z / ax, v: y / ax };
  }
  if (ay >= ax && ay >= az) {
    if (y >= 0) return { face: 2, u: x / ay, v: -z / ay };
    return { face: 3, u: x / ay, v: z / ay };
  }
  if (z >= 0) return { face: 4, u: x / az, v: y / az };
  return { face: 5, u: -x / az, v: y / az };
}

function v3Dot(a, b) {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
}

function v3Cross(a, b) {
  return [
    a[1] * b[2] - a[2] * b[1],
    a[2] * b[0] - a[0] * b[2],
    a[0] * b[1] - a[1] * b[0],
  ];
}

function v3Norm(a) {
  const l = Math.hypot(a[0], a[1], a[2]) || 1.0;
  return [a[0] / l, a[1] / l, a[2] / l];
}

function v3Add(a, b) {
  return [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
}

function v3Sub(a, b) {
  return [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
}

function v3Scale(a, s) {
  return [a[0] * s, a[1] * s, a[2] * s];
}

const EARTH_RADIUS_KM = 6371;
const formatRadius = (km) => `${Math.round(km).toLocaleString("fr-FR")} km`;

function axialTilt() {
  return ((state.params ? state.params.planet.axial_tilt_deg : 23.4) * Math.PI) / 180;
}

// The sun stays still while the planet turns: overhead at a latitude set by the tilt & the season
function sunDirection() {
  const season = state.params && state.params.atmosphere ? state.params.atmosphere.season_phase : 0;
  const lat = axialTilt() * season;
  const lon = state.lon + 0.75;
  return [Math.cos(lat) * Math.cos(lon), Math.sin(lat), Math.cos(lat) * Math.sin(lon)];
}

// The sun of close views: always on the side that light.rs works out shadows for, as high as the user wants
function sunAbove(up, east, north) {
  const high = (state.sunElevation * Math.PI) / 180;
  return v3Add(v3Scale(up, Math.sin(high)), v3Scale(v3Add(v3Scale(east, 0.790), v3Scale(north, 0.613)), Math.cos(high)));
}

// Scale of the heights of the tiles, where 0.034 stands for 8 km: the relief is drawn as high as it really is.
// It never depends on the camera: mountains keep the same shape from orbit to the ground.
function getReliefExag() {
  // Mountains keep their height in meters: they stand out more on a small planet.
  const radius = state.params ? state.params.planet.radius_km : EARTH_RADIUS_KM;
  return state.relief3D ? 8 / (0.034 * radius) : 0.0;
}

// How many times steeper than in reality the relief is drawn
const drawnSteepness = (reliefExag) => (reliefExag * 0.034 * state.params.planet.radius_km) / 8;

// Bilinearly sample rendered 3D terrain displacement at any unit sphere direction from the deepest cached tile
function sampleSurfaceDisp(dir, reliefExag) {
  if (reliefExag <= 0.0 || !state.view) return 0.0;
  const { face, u, v } = sphereToCube(dir);
  const cu = Math.max(-0.999999, Math.min(0.999999, u));
  const cv = Math.max(-0.999999, Math.min(0.999999, v));

  for (let lvl = MAX_LOD_LEVEL; lvl >= 0; lvl--) {
    const n = 1 << lvl;
    const fx = ((cu + 1.0) * 0.5) * n;
    const fy = ((cv + 1.0) * 0.5) * n;
    const tx = Math.max(0, Math.min(n - 1, Math.floor(fx)));
    const ty = Math.max(0, Math.min(n - 1, Math.floor(fy)));
    const key = tileKey(state.view.version, state.view.layer, face, lvl, tx, ty);
    const entry = state.tileCache.get(key);
    if (entry && entry.state === "ready" && entry.rawHeights) {
      const disp = heightIn(entry, fx - tx, fy - ty) * reliefExag;
      // The camera floats on the sea, unless the water is hidden to explore the sea floor
      return state.showWater ? Math.max(0.0, disp) : disp;
    }
  }
  return 0.0;
}

// How far up one can look: 104° from space, 140° near the ground, where there is a sky with its sun
function highestTilt() {
  return 1.82 + 0.62 * Math.max(0, Math.min(1, (0.012 - state.altitude) / 0.008));
}

function buildFreeCamera(reliefExag) {
  const cLat = Math.cos(state.lat), sLat = Math.sin(state.lat);
  const cLon = Math.cos(state.lon), sLon = Math.sin(state.lon);

  // Local ENU tangent frame at surface target
  const up = [cLat * cLon, sLat, cLat * sLon];
  const north = [-sLat * cLon, cLat, -sLat * sLon];
  const east = v3Norm(v3Cross(north, up));

  // Rotate horizontal axes by heading (yaw around local Up)
  const cH = Math.cos(state.heading), sH = Math.sin(state.heading);
  const hNorth = v3Add(v3Scale(north, cH), v3Scale(east, sH));
  const hEast = v3Sub(v3Scale(east, cH), v3Scale(north, sH));

  // Target sits on the actual 3D terrain surface
  const targetDisp = sampleSurfaceDisp(up, reliefExag);
  const targetPos = v3Scale(up, 1.0 + targetDisp);

  // Tilt camera from nadir (pitch=0) down to horizontal (pitch=PI/2) and upward
  state.pitch = Math.min(state.pitch, highestTilt());
  const cP = Math.cos(state.pitch), sP = Math.sin(state.pitch);
  const camOffsetDir = v3Sub(v3Scale(up, cP), v3Scale(hNorth, sP));
  let camPos = v3Add(targetPos, v3Scale(camOffsetDir, state.altitude));

  // Ground clearance guard: allow standing right on cliff rims & valley floors (~3 m clearance) without clipping
  let camR = Math.hypot(camPos[0], camPos[1], camPos[2]);
  const camDir = v3Scale(camPos, 1.0 / Math.max(1e-6, camR));
  let camGroundDisp = sampleSurfaceDisp(camDir, reliefExag);
  // Rocks also lean over what is next to them.
  if (state.altitude < 0.0001) {
    const aside = 1.5 / (state.params.planet.radius_km * 1000);
    for (const [e, n] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) camGroundDisp = Math.max(camGroundDisp, sampleSurfaceDisp(v3Norm(v3Add(camDir, v3Add(v3Scale(east, e * aside), v3Scale(north, n * aside)))), reliefExag));
  }
  const minClearance = Math.max(0.00000045, state.altitude * 0.04);
  const minCamR = 1.0 + camGroundDisp + minClearance;
  if (camR < minCamR) {
    camPos = v3Scale(camDir, minCamR);
    camR = minCamR;
  }

  // Camera orientation vectors (independent of globe center!)
  const camFwd = v3Norm(v3Add(v3Scale(up, -cP), v3Scale(hNorth, sP)));
  const camUp0 = v3Norm(v3Add(v3Scale(up, sP), v3Scale(hNorth, cP)));
  const camRight0 = hEast;

  // Apply roll around camera forward axis (3rd rotation axis)
  // Seen from space with its axis shown, the planet leans by its real tilt
  const fromSpace = Math.max(0, Math.min(1, (state.altitude - 0.15) / 0.6));
  const roll = state.roll + (state.showAxis ? axialTilt() * fromSpace : 0.0);
  const cR = Math.cos(roll), sR = Math.sin(roll);
  const camRight = v3Add(v3Scale(camRight0, cR), v3Scale(camUp0, sR));
  const camUp = v3Sub(v3Scale(camUp0, cR), v3Scale(camRight0, sR));

  // Pure orthonormal rotation view matrix (Relative-To-Eye: translation is done as pos - uCamPos)
  const viewRot = new Float32Array([
    camRight[0], camUp[0], -camFwd[0], 0,
    camRight[1], camUp[1], -camFwd[1], 0,
    camRight[2], camUp[2], -camFwd[2], 0,
    0, 0, 0, 1,
  ]);

  // Sun light direction fixed gently relative to camera orbit so terrain is always well-lit
  const lightDir = state.showAxis
    ? sunDirection()
    : sunAbove(up, east, north);

  return {
    camPos,
    camDir,
    aim: up,
    camR,
    camGroundDisp,
    camRight,
    camUp,
    camFwd,
    viewRot,
    lightDir,
    hEast,
    hNorth,
  };
}

// ---------------- Quadtree Tile Cache & Streaming ----------------
function tileKey(ver, layer, face, level, x, y) {
  return `${ver}:${layer}:${face}:${level}:${x}:${y}`;
}

function freeTile(entry) {
  for (const t of [entry.tex, entry.rocks, entry.kinds, entry.light, entry.space, entry.shore, entry.lift]) if (t) gl.deleteTexture(t);
  for (const b of [entry.heightBuf, entry.scatter?.buf]) if (b) gl.deleteBuffer(b);
}

// Replaced tiles, which what runs over several frames may still read
const replaced = [];

function evictOldTiles() {
  while (replaced.length && state.frameCounter - replaced[0].lastUsed > 60) freeTile(replaced.shift());
  if (state.tileCache.size <= MAX_CACHE_TILES) return;

  // 1. First drop any stale tiles from previous world versions or layers, once off screen
  for (const [k, entry] of state.tileCache.entries()) {
    if (entry.state === "ready" && state.frameCounter - entry.lastUsed > 60 && (entry.version !== state.version || entry.layer !== state.layer)) {
      freeTile(entry);
      state.tileCache.delete(k);
    }
  }
  if (state.tileCache.size <= MAX_CACHE_TILES) return;

  // 2. Evict only truly inactive tiles (not used in the last 60 frames) so visible tiles & ancestors NEVER thrash
  const entries = Array.from(state.tileCache.entries())
    .filter(([, v]) => v.state === "ready" && state.frameCounter - v.lastUsed > 60)
    .sort((a, b) => a[1].lastUsed - b[1].lastUsed);
  const toDrop = state.tileCache.size - MAX_CACHE_TILES + 32;
  for (let i = 0; i < Math.min(toDrop, entries.length); i++) {
    const [k, entry] = entries[i];
    freeTile(entry);
    state.tileCache.delete(k);
  }
}

// Goes on to a version of the world that only differs where `touched` tells: all tiles stay on screen, and those
// marked as stale are asked for again as they are drawn.
function keepTiles(version, touched) {
  const before = state.version;
  for (const [key, entry] of [...state.tileCache]) {
    if (entry.version !== before) continue;
    const [, layer, face, level, x, y] = key.split(":");
    state.tileCache.delete(key);
    state.tileCache.set(tileKey(version, layer, face, level, x, y), entry);
    entry.version = version;
    entry.stale ||= touched(Number(face), Number(level), Number(x), Number(y));
  }
  if (state.view?.version === before) state.view = { ...state.view, version };
  if (beds.version === before) beds.version = version; // the seed alone decides on them
  state.version = version;
}

function requestTile(face, level, x, y, priority, hidden = false) {
  const ver = state.version;
  const layer = state.layer;
  const key = tileKey(ver, layer, face, level, x, y);
  const inflight = state.inFlightMap.get(key);
  if (inflight) {
    inflight.neededFrame = state.frameCounter;
    inflight.hidden = hidden;
    return;
  }
  const known = state.tileCache.get(key);
  if ((known && !known.stale) || state.pendingKeys.has(key)) return;
  state.pendingKeys.add(key);
  state.pendingQueue.push({ key, ver, layer, face, level, x, y, priority, hidden });
}

function abortStaleFetches() {
  const ver = state.version;
  const layer = state.layer;
  const cutoff = state.frameCounter - 2;
  for (const [key, info] of state.inFlightMap.entries()) {
    if (info.ver !== ver || info.layer !== layer || info.neededFrame < cutoff) {
      info.controller.abort();
      state.inFlightMap.delete(key);
      const cached = state.tileCache.get(key);
      if (cached && cached.state === "loading") {
        state.tileCache.delete(key);
      }
      state.inFlight = Math.max(0, state.inFlight - 1);
    }
  }
}

// Interleaves (height, dh/du, dh/dv, level of the beds) for every patch vertex, skirts included.
function buildReliefAttributes(heights, tileStep, tops) {
  const N = TILE_MESH_RES;
  const half = (0.25 * (N - 1)) / tileStep;
  // Second-order differences two vertices away, one-sided near tile borders so neighbouring tiles shade alike.
  // `s` is the distance between neighbours in the array.
  const slope = (src, i, s) => {
    if (i < 2) return (-3 * heights[src] + 4 * heights[src + 2 * s] - heights[src + 4 * s]) * half;
    if (i > N - 3) return (3 * heights[src] - 4 * heights[src - 2 * s] + heights[src - 4 * s]) * half;
    return (heights[src + 2 * s] - heights[src - 2 * s]) * half;
  };
  const out = new Float32Array(patchGrid.totalVerts * 4);
  for (let i = 0; i < patchGrid.totalVerts; i++) {
    const src = patchGrid.heightMapIdx[i];
    const x = src % N;
    const y = (src - x) / N;
    out[i * 4] = heights[src];
    out[i * 4 + 1] = slope(src, x, 1);
    out[i * 4 + 2] = slope(src, y, N);
    out[i * 4 + 3] = tops[src];
  }
  return out;
}

const tileAbove = ({ entry, face, level, step, u0, v0 }, rise) =>
  state.tileCache.get(tileKey(entry.version, entry.layer, face, level - rise, Math.round((u0 + 1) / step) >> rise, Math.round((v0 + 1) / step) >> rise));

// Heights of a tile, eased near its sides to those of the coarser tiles drawn next to it, so that no
// gap opens between them. `rises` tells how many levels coarser each side is (left, right, low, high), and
// STITCH how many vertices wide the strip is.
function stitchedHeights(item, rises) {
  const N = TILE_MESH_RES, own = item.entry.rawHeights, out = new Float32Array(own);
  const x = Math.round((item.u0 + 1) / item.step), y = Math.round((item.v0 + 1) / item.step);
  rises.forEach((rise, side) => {
    if (!rise) return;
    const up = tileAbove(item, rise);
    if (!up || up.state !== "ready") return;
    const k = 1 / (1 << rise), ox = (x & ((1 << rise) - 1)) * (N - 1) * k, oy = (y & ((1 << rise) - 1)) * (N - 1) * k;
    const h = up.rawHeights;
    for (let a = 0; a < N; a++) {
      for (let d = 0; d < STITCH; d++) {
        const along = side & 1 ? N - 1 - d : d, [i, j] = side < 2 ? [along, a] : [a, along];
        const px = ox + i * k, py = oy + j * k, cx = Math.min(N - 2, px | 0), cy = Math.min(N - 2, py | 0), fx = px - cx, fy = py - cy;
        const at = cy * N + cx;
        const target = (h[at] * (1 - fx) + h[at + 1] * fx) * (1 - fy) + (h[at + N] * (1 - fx) + h[at + N + 1] * fx) * fy;
        const t = 1 - d / STITCH, w = t * t * (3 - 2 * t);
        out[j * N + i] += (target - out[j * N + i]) * w;
      }
    }
  });
  return out;
}

// Finds the sides of the tiles to draw that touch coarser ones, and updates the few that changed.
function stitchTiles(drawList) {
  const areas = new Map();
  const key = (face, level, x, y) => ((face * 32 + level) * 131072 + x) * 131072 + y;
  for (const item of drawList) {
    const x = Math.round((item.u0 + 1) / item.step), y = Math.round((item.v0 + 1) / item.step);
    if (!item.part) areas.set(key(item.face, item.level, x, y), item.level);
    else {
      const q = patchGrid.quadrants.indexOf(item.part), s = patchGrid.sixteenths.indexOf(item.part);
      if (q >= 0) areas.set(key(item.face, item.level + 1, x * 2 + (q & 1), y * 2 + (q >> 1)), item.level);
      else areas.set(key(item.face, item.level + 2, x * 4 + (s & 3), y * 4 + (s >> 2)), item.level);
    }
  }
  let budget = 24;
  for (const item of drawList) {
    if (item.part || item.level < 3) continue;
    const n = 1 << item.level;
    const x = Math.round((item.u0 + 1) / item.step), y = Math.round((item.v0 + 1) / item.step);
    const rises = [[-1, 0], [1, 0], [0, -1], [0, 1]].map(([dx, dy]) => {
      const [a, b] = [x + dx, y + dy];
      if (a < 0 || b < 0 || a >= n || b >= n) return 0;
      for (let up = 0; up <= 6 && up <= item.level; up++) {
        const level = areas.get(key(item.face, item.level - up, a >> up, b >> up));
        if (level !== undefined) return Math.max(0, item.level - level);
      }
      return 0; // finer tiles there: they come to this one
    });
    const wanted = rises.join();
    // The tiles that the edges come from may be replaced.
    const from = rises.map((rise) => rise && tileAbove(item, rise)?.id).join();
    if ((wanted === (item.entry.stitch || "0,0,0,0") && from === (item.entry.stitchedFrom || "0,0,0,0")) || budget-- <= 0) continue;
    Object.assign(item.entry, { stitch: wanted, stitchedFrom: from });
    const heights = wanted === "0,0,0,0" ? item.entry.rawHeights : stitchedHeights(item, rises);
    gl.bindBuffer(gl.ARRAY_BUFFER, item.entry.heightBuf);
    gl.bufferData(gl.ARRAY_BUFFER, buildReliefAttributes(heights, item.step, item.entry.tops), gl.STATIC_DRAW);
  }
}

let tilesMade = 0;
function pumpTileQueue() {
  if (state.inFlight >= MAX_CONCURRENT_FETCH || state.pendingQueue.length === 0) return;
  // A coarse view of everything first, then whatever covers most of the screen: the ground at the feet
  // of the camera must not wait for the whole horizon.
  const rank = (job) => (job.level <= 4 ? job.level - 100 : Math.log2(job.priority) + job.level);
  state.pendingQueue.sort((a, b) => a.hidden - b.hidden || rank(a) - rank(b));

  while (state.inFlight < MAX_CONCURRENT_FETCH && state.pendingQueue.length > 0) {
    if (state.pendingQueue[0].hidden && state.inFlight >= MAX_HIDDEN_FETCH) break;
    const job = state.pendingQueue.shift();
    state.pendingKeys.delete(job.key);
    if (job.ver !== state.version || job.layer !== state.layer) continue;
    const old = state.tileCache.get(job.key);
    if ((old && !old.stale) || state.inFlightMap.has(job.key)) continue;

    const controller = new AbortController();
    state.inFlightMap.set(job.key, {
      controller,
      ver: job.ver,
      layer: job.layer,
      neededFrame: state.frameCounter,
      hidden: job.hidden,
    });
    if (!old) state.tileCache.set(job.key, { state: "loading", lastUsed: state.frameCounter });
    state.inFlight++;

    const url = `/api/tile?ver=${job.ver}&face=${job.face}&level=${job.level}&x=${job.x}&y=${job.y}&layer=${encodeURIComponent(job.layer)}`;
    // An answer lost on the way (server restarted) is asked for again instead of leaving a hole.
    const lost = setTimeout(() => controller.abort(), TILE_TIMEOUT_MS);
    fetch(url, { signal: controller.signal })
      .then((res) => {
        if (res.status === 409 && job.ver === state.version) followWorld();
        if (!res.ok) throw new Error("tile fetch failed");
        return res.arrayBuffer();
      })
      .then((buf) => {
        if (!state.inFlightMap.delete(job.key)) return; // already aborted
        state.inFlight = Math.max(0, state.inFlight - 1);
        if (job.ver !== state.version || job.layer !== state.layer) {
          if (state.tileCache.get(job.key)?.state === "loading") state.tileCache.delete(job.key);
          pumpTileQueue();
          return;
        }
        const rawHeights = new Float32Array(buf, 0, TILE_MESH_RES * TILE_MESH_RES);
        const rgb = new Uint8Array(buf, TILE_MESH_RES * TILE_MESH_RES * 4, TILE_TEX_RES * TILE_TEX_RES * 3);

        // Bytes between the texture & the levels of the beds, which come before the plants
        const cells = TILE_TEX_RES * TILE_TEX_RES, isPhysical = job.layer === "physical";
        const topsAt = TILE_MESH_RES * TILE_MESH_RES * 4 + cells * 3 + 16
          + (isPhysical ? ROCK_TEX_RES * ROCK_TEX_RES * 4 + cells * 9 + (job.level <= LAST_SPACE_LEVEL ? cells * 3 : 0) : 0);
        const tops = new Float32Array(buf.slice(topsAt, topsAt + TILE_MESH_RES * TILE_MESH_RES * 4));
        const relief = buildReliefAttributes(rawHeights, 2 / (1 << job.level), tops);
        let minH = Infinity, maxH = -Infinity;
        for (const h of rawHeights) {
          if (h < minH) minH = h;
          if (h > maxH) maxH = h;
        }

        const heightBuf = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, heightBuf);
        gl.bufferData(gl.ARRAY_BUFFER, relief, gl.STATIC_DRAW);

        const upload = (inner, res, format, pixels) => {
          const tex = gl.createTexture();
          gl.activeTexture(gl.TEXTURE0);
          gl.bindTexture(gl.TEXTURE_2D, tex);
          gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
          gl.texImage2D(gl.TEXTURE_2D, 0, inner, res, res, 0, format, gl.UNSIGNED_BYTE, pixels);
          gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
          gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
          gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
          gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
          if (anisoExt) {
            gl.texParameterf(gl.TEXTURE_2D, anisoExt.TEXTURE_MAX_ANISOTROPY_EXT, maxAniso);
          }
          gl.generateMipmap(gl.TEXTURE_2D);
          return tex;
        };
        const tex = upload(gl.RGB8, TILE_TEX_RES, gl.RGB, rgb);
        const cornersAt = TILE_MESH_RES * TILE_MESH_RES * 4 + TILE_TEX_RES * TILE_TEX_RES * 3;
        // Only the physical map carries the rocks apart from what covers them.
        const rockBytes = job.layer === "physical" ? ROCK_TEX_RES * ROCK_TEX_RES * 4 : 0;
        const rocks = rockBytes ? upload(gl.RGBA8, ROCK_TEX_RES, gl.RGBA, new Uint8Array(buf, cornersAt + 16, rockBytes)) : null;
        const kindsAt = cornersAt + 16 + rockBytes, kindBytes = rocks ? TILE_TEX_RES * TILE_TEX_RES : 0;
        const kinds = rocks ? kindTexture(TILE_TEX_RES, new Uint8Array(buf, kindsAt, kindBytes)) : null;
        const light = rocks ? upload(gl.RGBA8, TILE_TEX_RES, gl.RGBA, new Uint8Array(buf, kindsAt + kindBytes, kindBytes * 4)) : null;
        const spaceBytes = rocks && job.level <= LAST_SPACE_LEVEL ? TILE_TEX_RES * TILE_TEX_RES * 3 : 0;
        const space = spaceBytes ? upload(gl.RGB8, TILE_TEX_RES, gl.RGB, new Uint8Array(buf, kindsAt + kindBytes * 5, spaceBytes)) : null;
        const shores = new Uint8Array(buf, kindsAt + kindBytes * 5 + spaceBytes, kindBytes * 4);
        const shore = rocks ? upload(gl.RGBA8, TILE_TEX_RES, gl.RGBA, shores) : null;

        const former = state.tileCache.get(job.key);
        if (former?.stale) replaced.push(former);
        state.tileCache.set(job.key, {
          state: "ready",
          id: ++tilesMade,
          tex,
          fresh: isPhysical && hasFreshWater(shores),
          heightBuf,
          rawHeights: new Float32Array(rawHeights),
          minH,
          maxH,
          rocks,
          kinds,
          light,
          space,
          shore,
          beds: new Float32Array(buf, cornersAt, 4).slice(),
          tops,
          scatter: readScatter(buf, topsAt + TILE_MESH_RES * TILE_MESH_RES * 4),
          lastUsed: state.frameCounter,
          version: job.ver,
          layer: job.layer,
        });
        evictOldTiles();
        pumpTileQueue();
      })
      .catch(() => {
        if (state.inFlightMap.delete(job.key)) {
          state.inFlight = Math.max(0, state.inFlight - 1);
          const cur = state.tileCache.get(job.key);
          if (cur && cur.state === "loading") state.tileCache.delete(job.key);
          pumpTileQueue();
        }
      })
      .finally(() => clearTimeout(lost));
  }
}

// ---------------- What is really on screen ----------------
// While tiles are missing, a small picture of the ground tells which sixteenths of the drawn tiles own at
// least one pixel. The others, behind a mountain or just off the edges, get their details last: they
// end up as fine as before, but what one looks at no longer waits for them.
const sight = { program: null, frame: null, width: 0, height: 0, buffer: null, bytes: null, waiting: null, pass: 0, next: 0 };
const SIGHT_MS = 80;

function drawSight(drawList, viewProjRot, cam, reliefExag) {
  if (!sight.program) {
    sight.program = linkProgram(VS_SRC, `#version 300 es
precision highp float;
in vec2 vUV;
uniform float uItem;
out vec4 outColor;
void main() {
  vec2 cell = min(floor(vUV * 4.0), 3.0);
  outColor = vec4(mod(uItem, 256.0), floor(uItem / 256.0), cell.y * 4.0 + cell.x, 255.0) / 255.0;
}`, ["uViewProjRot", "uCenter", "uFromCam", "uFace", "uOrigin", "uStep", "uReliefScale", "uItem", "uLifted"]);
    sight.frame = gl.createFramebuffer();
    sight.color = gl.createRenderbuffer();
    sight.depth = gl.createRenderbuffer();
    sight.buffer = gl.createBuffer();
  }
  // Finer in height: ground seen at a grazing angle is only a few pixels high.
  const w = Math.max(1, Math.min(320, canvas.width >> 2)), h = Math.max(1, Math.min(540, canvas.height >> 1));
  gl.bindFramebuffer(gl.FRAMEBUFFER, sight.frame);
  if (sight.width !== w || sight.height !== h) {
    Object.assign(sight, { width: w, height: h, bytes: new Uint8Array(w * h * 4) });
    for (const [target, format, at] of [[sight.color, gl.RGBA8, gl.COLOR_ATTACHMENT0], [sight.depth, gl.DEPTH_COMPONENT24, gl.DEPTH_ATTACHMENT]]) {
      gl.bindRenderbuffer(gl.RENDERBUFFER, target);
      gl.renderbufferStorage(gl.RENDERBUFFER, format, w, h);
      gl.framebufferRenderbuffer(gl.FRAMEBUFFER, at, gl.RENDERBUFFER, target);
    }
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, sight.buffer);
    gl.bufferData(gl.PIXEL_PACK_BUFFER, w * h * 4, gl.STREAM_READ);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
  }
  gl.viewport(0, 0, w, h);
  gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
  const at = sight.program.loc;
  gl.useProgram(sight.program.program);
  gl.bindVertexArray(patchGrid.vao);
  gl.uniformMatrix4fv(at.uViewProjRot, false, viewProjRot);
  gl.uniform1f(at.uReliefScale, reliefExag);
  gl.enableVertexAttribArray(2);
  gl.enableVertexAttribArray(3);
  drawList.forEach((item, i) => {
    const mid = cubeToSphere(item.face, item.u0 + 0.5 * item.step, item.v0 + 0.5 * item.step);
    gl.uniform1i(at.uFace, item.face);
    gl.uniform3f(at.uCenter, mid[0], mid[1], mid[2]);
    gl.uniform3f(at.uFromCam, mid[0] - cam.camPos[0], mid[1] - cam.camPos[1], mid[2] - cam.camPos[2]);
    gl.uniform2f(at.uOrigin, item.u0, item.v0);
    gl.uniform1f(at.uStep, item.step);
    gl.uniform1f(at.uItem, i + 1);
    gl.bindBuffer(gl.ARRAY_BUFFER, item.entry.heightBuf);
    gl.vertexAttribPointer(2, 3, gl.FLOAT, false, 16, 0);
    gl.vertexAttribPointer(3, 1, gl.FLOAT, false, 16, 12);
    gl.drawElements(gl.TRIANGLES, item.part ? item.part.count : patchGrid.indexCount, gl.UNSIGNED_SHORT, item.part ? item.part.offset : 0);
  });
  // Read once the graphics card is done, a few frames later: waiting for it would freeze the picture.
  gl.bindBuffer(gl.PIXEL_PACK_BUFFER, sight.buffer);
  gl.readPixels(0, 0, w, h, gl.RGBA, gl.UNSIGNED_BYTE, 0);
  gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  gl.viewport(0, 0, canvas.width, canvas.height);
  sight.waiting = { fence: gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0), items: drawList.map((d) => ({ entry: d.entry, cells: d.part ? d.part.cells : 0xffff })) };
  gl.flush();
}

function readSight() {
  if (!sight.waiting) return;
  const { fence, items } = sight.waiting;
  if (gl.getSyncParameter(fence, gl.SYNC_STATUS) !== gl.SIGNALED) return;
  gl.deleteSync(fence);
  sight.waiting = null;
  gl.bindBuffer(gl.PIXEL_PACK_BUFFER, sight.buffer);
  gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, sight.bytes);
  gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
  const seen = new Uint16Array(items.length + 1), px = sight.bytes;
  for (let i = 0; i < px.length; i += 4) seen[px[i] | (px[i + 1] << 8)] |= 1 << px[i + 2];
  sight.pass++;
  items.forEach(({ entry, cells }, i) => {
    if (entry.sightPass !== sight.pass) Object.assign(entry, { sightPass: sight.pass, sightDrawn: 0, sightSeen: 0 });
    entry.sightDrawn |= cells;
    entry.sightSeen |= seen[i + 1];
  });
}

// Whether none of these sixteenths of a tile showed in the last picture. Unknown counts as visible.
const isHidden = (entry, cells) =>
  !isCut() && entry.sightPass === sight.pass && (entry.sightDrawn & cells) === cells && !(entry.sightSeen & cells);

// ---------------- Quadtree Selection & Rendering ----------------
function resizeCanvas() {
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const w = Math.floor(canvas.clientWidth * dpr);
  const h = Math.floor(canvas.clientHeight * dpr);
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
}

// Whether the surface of the sea is drawn over its floor
const seaIsDrawn = (layer, reliefExag) => state.showWater && reliefExag > 0.0 && (layer === "physical" || layer === "elevation");

// Tiles to draw for one world & layer. With `streaming`, also queues the missing ones.
// `rootsReady` tells whether the whole visible globe is covered.
function selectQuadtreeNodes(cam, aspect, reliefExag, { version, layer }, streaming) {
  const drawList = [];
  // Tiles in sight that carry plants & stones, even where finer tiles are drawn over them
  drawList.scatter = [];
  let rootsReady = true;

  const tanHalfY = Math.tan(((42 * Math.PI) / 180) * 0.5);
  const tanHalfX = tanHalfY * aspect;
  const cosHalfX = 1.0 / Math.hypot(1.0, tanHalfX);
  const cosHalfY = 1.0 / Math.hypot(1.0, tanHalfY);
  // Ground beyond the horizon is hidden by what lies in between, at least as high as the lowest
  // ground on screen.
  const rHidden = 1.0 + (state.lowestGround - 0.001) * reliefExag;
  const camHorizon = Math.acos(Math.min(1.0, rHidden / cam.camR));
  // A tile is split when its texels get larger than screen pixels, and never before: each level
  // too many costs four times as many tiles.
  const splitRatio = Math.max(0.17, ((TILE_TEX_RES - 1) * 2.0 * tanHalfY) / Math.max(1, canvas.height));
  const hasSea = seaIsDrawn(layer, reliefExag);
  const ANY_HEIGHT = { minH: -0.047, maxH: 0.077 }; // up to 18 km

  // Evaluates visibility & priority for a patch; returns null if behind horizon or outside frustum.
  // `bounds` holds the lowest & highest ground of the tile, or of its parent.
  function evalPatch(face, level, x, y, bounds) {
    const step = 2.0 / (1 << level);
    const u0 = -1.0 + x * step;
    const v0 = -1.0 + y * step;
    const cu = u0 + step * 0.5;
    const cv = v0 + step * 0.5;

    const center = cubeToSphere(face, cu, cv);

    // Sphere around the patch. Finer tiles may exceed the heights seen by their parent a little.
    const slack = 0.25 * (bounds.maxH - bounds.minH) + Math.min(0.0016, step);
    const rLow = 1.0 + (bounds.minH - slack) * reliefExag;
    const rHigh = 1.0 + (bounds.maxH + slack) * reliefExag;
    const rMid = 0.5 * (rLow + rHigh);
    const corners = [
      cubeToSphere(face, u0, v0),
      cubeToSphere(face, u0 + step, v0),
      cubeToSphere(face, u0, v0 + step),
      cubeToSphere(face, u0 + step, v0 + step),
    ];
    // The corners are the points furthest from the middle.
    let chord = 0.0;
    for (const c of corners) chord = Math.max(chord, Math.hypot(c[0] - center[0], c[1] - center[1], c[2] - center[2]));
    // The sea shows its surface, however deep its floor; what lies far below it is hidden.
    const top = hasSea ? Math.max(1.0, rHigh) : rHigh;
    const bottom = hasSea && layer === "physical" ? Math.max(1.0 - 0.0007 * reliefExag, rLow) : rLow;
    const patchRadius = 1.02 * chord * top + 0.5 * (top - bottom);
    if (level >= 1) {
      const away = Math.acos(Math.max(-1.0, Math.min(1.0, v3Dot(center, cam.camDir)))) - 2.04 * Math.asin(Math.min(1.0, 0.5 * chord));
      if (away > camHorizon + Math.acos(Math.min(1.0, rHidden / top))) return null; // Behind planetary horizon
    }

    const rel = v3Sub(v3Scale(center, 0.5 * (bottom + top)), cam.camPos);
    const vz = v3Dot(rel, cam.camFwd);
    let screenBias = 0.0;
    // Trees beside or behind the camera are out of sight, not their shadows.
    const besides = level <= PLANT_LEVEL && state.showPlants && layer === "physical" && Math.hypot(...rel) < patchRadius + SHADOW_REACH_M / (1000 * state.params.planet.radius_km);
    if (level >= 1) {
      if (vz < -patchRadius && !besides) return null; // Behind camera
      const zSafe = Math.max(0.00001, vz);
      const vx = v3Dot(rel, cam.camRight);
      const vy = v3Dot(rel, cam.camUp);
      // Distance to each side plane of the view pyramid
      if ((Math.abs(vx) - vz * tanHalfX) * cosHalfX > patchRadius && !besides) return null;
      if ((Math.abs(vy) - vz * tanHalfY) * cosHalfY > patchRadius && !besides) return null;
      // Normalized angular distance from screen center (0 at center, ~1 at edges)
      screenBias = Math.hypot(vx / (zSafe * tanHalfX + 1e-6), vy / (zSafe * tanHalfY + 1e-6));
    }

    // Closest ground of the patch, at the altitude nearest to the camera's
    const rEst = Math.max(rLow, Math.min(rHigh, cam.camR));
    const dist = Math.max(
      0.00001,
      Math.hypot(
        center[0] * rEst - cam.camPos[0],
        center[1] * rEst - cam.camPos[1],
        center[2] * rEst - cam.camPos[2]
      )
    );
    let minDist = dist;
    for (const c of corners) {
      const d = Math.hypot(
        c[0] * rEst - cam.camPos[0],
        c[1] * rEst - cam.camPos[1],
        c[2] * rEst - cam.camPos[2]
      );
      if (d < minDist) minDist = d;
    }

    // Ground seen at a grazing angle is squashed on screen: it needs less detail
    const grazing = Math.sqrt(Math.max(0.35, Math.min(1.0, (2.5 * Math.max(0.0, cam.camR - rMid)) / minDist)));

    // Prioritize tiles closest to camera and centered in view
    const priority = minDist * (1.0 + screenBias * 0.85);
    // Tiles near the corners of the cube cover less ground
    const size = step * Math.pow(1.0 + cu * cu + cv * cv, -0.75);
    // The camera stands on the ground below it & turns around the one it aims at, seen or not.
    const under = [cam.camDir, cam.aim].some((d) => Math.hypot(d[0] - center[0], d[1] - center[1], d[2] - center[2]) <= chord);
    return { u0, v0, step, ratio: (size * grazing) / Math.max(0.000001, minDist), priority, under };
  }

  const find = (face, level, x, y) => state.tileCache.get(tileKey(version, layer, face, level, x, y));
  const isReady = (face, level, x, y) => find(face, level, x, y)?.state === "ready";

  function visit(face, level, x, y, precomputed) {
    const key = tileKey(version, layer, face, level, x, y);
    const entry = state.tileCache.get(key);
    if (entry) {
      entry.lastUsed = state.frameCounter;
    }
    const ready = entry && entry.state === "ready";
    // The first levels span too much ground for their heights to tell where they are visible.
    const bounds = ready ? entry : ANY_HEIGHT;
    const info = (!ready && precomputed) || evalPatch(face, level, x, y, bounds);
    if (!info) return;
    const { u0, v0, step, ratio, priority } = info;
    if (!ready) {
      if (level === 0) rootsReady = false;
      if (streaming) requestTile(face, level, x, y, priority);
      return;
    }

    if (entry.scatter) drawList.scatter.push({ face, u0, v0, step, entry });

    // Crisp 1:1 screen pixel density without over-subdividing orbital tiles (LoD 2..3 from orbit, down to LoD 17 close-up)
    const threshold = entry.wasSplit ? splitRatio * 0.76 : splitRatio;
    const wantSplit = level < MAX_LOD_LEVEL && (level < 2 || ratio > threshold);

    // What an edit has changed is drawn as it was until the new tile comes. Those under finer ones come last: only the
    // edges of these depend on them, see stitchedHeights.
    if (streaming && entry.stale) requestTile(face, level, x, y, priority, (wantSplit && !entry.scatter) || isHidden(entry, 0xffff));

    if (wantSplit) {
      const cLevel = level + 1;
      const cx = x * 2;
      const cy = y * 2;
      entry.wasSplit = true;
      for (let q = 0; q < 4; q++) {
        const qx = cx + (q & 1);
        const qy = cy + (q >> 1);
        // Out of sight: neither asked for nor waited for
        const cInfo = evalPatch(face, cLevel, qx, qy, bounds);
        if (!cInfo) continue;
        if (isReady(face, cLevel, qx, qy)) {
          visit(face, cLevel, qx, qy, cInfo);
          continue;
        }
        // A child that would be split at once is skipped: its own children are asked for in its place. They
        // also stand in for a child still missing when moving away.
        const inner = [];
        let anyReady = false;
        for (let k = 0; cLevel < MAX_LOD_LEVEL && k < 4; k++) {
          const gx = qx * 2 + (k & 1);
          const gy = qy * 2 + (k >> 1);
          const gInfo = evalPatch(face, cLevel + 1, gx, gy, bounds);
          if (!gInfo) continue;
          const ready = isReady(face, cLevel + 1, gx, gy);
          anyReady ||= ready;
          inner.push({ gx, gy, gInfo, ready });
        }
        const deeper = cLevel < MAX_LOD_LEVEL && (cLevel < 2 || cInfo.ratio > (anyReady ? 0.76 : 1.0) * splitRatio);
        if (streaming && (!deeper || cLevel < 3 || (cLevel === PLANT_LEVEL && layer === "physical"))) requestTile(face, cLevel, qx, qy, cInfo.priority, !cInfo.under && isHidden(entry, patchGrid.quadrants[q].cells));
        for (const { gx, gy, gInfo, ready } of inner) {
          if (streaming && deeper && !ready) requestTile(face, cLevel + 1, gx, gy, gInfo.priority, !gInfo.under && isHidden(entry, 1 << ((gy - y * 4) * 4 + (gx - x * 4))));
        }
        if (!anyReady) {
          // This quadrant of the tile stands in until something better arrives
          drawList.push({ face, level, u0, v0, step, entry, part: patchGrid.quadrants[q] });
          continue;
        }
        // Each tile shows as soon as it arrives, without waiting for its neighbours.
        for (const g of inner) {
          if (g.ready) visit(face, cLevel + 1, g.gx, g.gy, g.gInfo);
          else drawList.push({ face, level, u0, v0, step, entry, part: patchGrid.sixteenths[(g.gy - y * 4) * 4 + (g.gx - x * 4)] });
        }
      }
      return;
    }
    entry.wasSplit = false;
    drawList.push({ face, level, u0, v0, step, entry, ratio });
  }

  for (let face = 0; face < 6; face++) {
    visit(face, 0, 0, 0, null);
  }
  return { drawList, rootsReady };
}

// Longest time the previous world or layer stays on screen while the next one gains its details.
const VIEW_SWITCH_MS = 350;

// Queues the tiles of the current world & layer, and returns those to draw: the previous ones
// until the new ones look as sharp, so that neither a change of layer nor a generation shows an
// empty or blurry globe.
function updateTiles(cam, aspect, reliefExag) {
  state.pendingQueue.length = 0;
  state.pendingKeys.clear();
  const wanted = { version: state.version, layer: state.layer };
  const next = selectQuadtreeNodes(cam, aspect, reliefExag, wanted, true);
  const complete = state.pendingQueue.length === 0 && state.inFlight === 0;
  abortStaleFetches();
  pumpTileQueue();

  const shown = state.view;
  if (shown && shown.version === wanted.version && shown.layer === wanted.layer) {
    state.viewDeadline = 0;
    return next.drawList;
  }
  const now = performance.now();
  if (!state.viewDeadline) state.viewDeadline = now + VIEW_SWITCH_MS;
  if (!shown || (next.rootsReady && (complete || now > state.viewDeadline))) {
    state.view = wanted;
    state.viewDeadline = 0;
    return next.drawList;
  }
  return selectQuadtreeNodes(cam, aspect, reliefExag, shown, false).drawList;
}

function updateLodHud(drawList, cam) {
  if (!state.params) return;
  const rKm = state.params.planet.radius_km || 6371;
  const altKm = Math.max(0.001, (cam.camR - 1.0 - cam.camGroundDisp) * rKm);
  let maxLvl = 0;
  for (const d of drawList) {
    if (d.level > maxLvl) maxLvl = d.level;
  }

  // Approximate meters per texture pixel at maxLvl
  const step = 2.0 / (1 << maxLvl);
  const pxMeters = (step * 0.7854 / (TILE_TEX_RES - 1)) * rKm * 1000;

  let altText;
  if (altKm >= 100) altText = `Altitude : ${Math.round(altKm).toLocaleString("fr-FR")} km`;
  else if (altKm >= 1.0) altText = `Altitude : ${altKm.toFixed(2)} km`;
  else altText = `Altitude : ${Math.round(altKm * 1000)} m`;

  document.getElementById("lodAlt").textContent = altText;
  document.getElementById("lodLevel").textContent = `LoD : ${maxLvl}`;
  document.getElementById("lodRes").textContent =
    pxMeters >= 1000
      ? `~${(pxMeters / 1000).toFixed(1)} km/px`
      : pxMeters >= 10
        ? `~${Math.round(pxMeters)} m/px`
        : `~${pxMeters.toFixed(1)} m/px`;
  const tiltDeg = Math.round((state.pitch * 180) / Math.PI);
  const rollDeg = Math.round((state.roll * 180) / Math.PI);
  document.getElementById("lodTilt").textContent =
    rollDeg !== 0 ? `Inclinaison : ${tiltDeg}° (Roulis ${rollDeg}°)` : `Inclinaison : ${tiltDeg}°`;
  document.getElementById("lodTiles").textContent = `Tuiles : ${drawList.length}`;
}

// ---------------- Rotation axis, equator, tropics & polar circles ----------------
const axisProgram = (() => {
  const p = gl.createProgram();
  gl.attachShader(p, compileShader(gl.VERTEX_SHADER, `#version 300 es
precision highp float;
layout(location = 0) in vec3 aPos;
uniform mat4 uViewProjRot;
uniform vec3 uCamPos;
void main() { gl_Position = uViewProjRot * vec4(aPos - uCamPos, 1.0); }`));
  gl.attachShader(p, compileShader(gl.FRAGMENT_SHADER, `#version 300 es
precision highp float;
uniform vec4 uColor;
out vec4 outColor;
${LIGHT_GLSL}
void main() { outColor = vec4(fromDisplay(uColor.rgb), uColor.a); }`));
  gl.linkProgram(p);
  return p;
})();
const axisLoc = {
  uViewProjRot: gl.getUniformLocation(axisProgram, "uViewProjRot"),
  uCamPos: gl.getUniformLocation(axisProgram, "uCamPos"),
  uColor: gl.getUniformLocation(axisProgram, "uColor"),
};
const axisVao = gl.createVertexArray();
const axisBuf = gl.createBuffer();

function drawAxis(viewProjRot, cam) {
  gl.useProgram(axisProgram);
  gl.bindVertexArray(axisVao);
  gl.bindBuffer(gl.ARRAY_BUFFER, axisBuf);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
  gl.uniformMatrix4fv(axisLoc.uViewProjRot, false, viewProjRot);
  gl.uniform3f(axisLoc.uCamPos, cam.camPos[0], cam.camPos[1], cam.camPos[2]);
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
  gl.disable(gl.CULL_FACE);
  const draw = (mode, points, color) => {
    gl.uniform4fv(axisLoc.uColor, color);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(points), gl.DYNAMIC_DRAW);
    gl.drawArrays(mode, 0, points.length / 3);
  };
  // Ribbons rather than lines, which browsers draw one pixel wide
  const circle = (lat, color) => {
    const pts = [];
    const half = 0.0013 * Math.min(2.0, 0.4 + state.altitude);
    for (let i = 0; i <= 256; i++) {
      const lon = (i / 256) * 2 * Math.PI;
      for (const l of [lat - half, lat + half]) {
        pts.push(1.0045 * Math.cos(l) * Math.cos(lon), 1.0045 * Math.sin(l), 1.0045 * Math.cos(l) * Math.sin(lon));
      }
    }
    draw(gl.TRIANGLE_STRIP, pts, color);
  };
  const tilt = axialTilt();
  circle(0, [1.0, 0.42, 0.36, 0.85]);
  if (tilt > 0.005) {
    for (const s of [1, -1]) {
      circle(s * tilt, [1.0, 0.82, 0.35, 0.7]);
      circle(s * (Math.PI / 2 - tilt), [0.50, 0.82, 1.0, 0.7]);
    }
  }
  // The axis itself, a thin rod through both poles
  const rod = (from, to, color) => {
    const pts = [];
    const w = 0.006;
    for (let i = 0; i <= 12; i++) {
      const a = (i / 12) * 2 * Math.PI;
      pts.push(w * Math.cos(a), from, w * Math.sin(a), w * Math.cos(a), to, w * Math.sin(a));
    }
    draw(gl.TRIANGLE_STRIP, pts, color);
  };
  rod(0.99, 1.28, [1.0, 0.45, 0.35, 1.0]); // North
  rod(-0.99, -1.28, [0.75, 0.85, 1.0, 1.0]); // South
  gl.enable(gl.CULL_FACE);
  gl.disable(gl.BLEND);
}

// While tiles load, the graphics card works them out: as long as nothing moves, half of the pictures are enough.
let lastLook = "", lastDrawn = 0;
function mayRest() {
  const look = [state.lat, state.lon, state.altitude, state.pitch, state.heading, state.roll, state.layer, canvas.clientWidth, canvas.clientHeight].join();
  const still = look === lastLook && !state.dragging && !state.keysDown.size && (state.pendingQueue.length > 0 || state.inFlight > 0);
  const now = performance.now();
  if (still && now - lastDrawn < 30) return true;
  [lastLook, lastDrawn] = [look, now];
  return false;
}

function renderLoop() {
  if (mayRest()) {
    requestAnimationFrame(renderLoop);
    return;
  }
  state.frameCounter++;
  resizeCanvas();

  // Keyboard smooth roll (Q / E) + valley/cliff flight (Arrow keys)
  if (state.keysDown.has("KeyQ")) state.roll -= 0.025;
  if (state.keysDown.has("KeyE")) state.roll += 0.025;

  if (
    state.lastCam &&
    (state.keysDown.has("ArrowUp") ||
      state.keysDown.has("ArrowDown") ||
      state.keysDown.has("ArrowLeft") ||
      state.keysDown.has("ArrowRight"))
  ) {
    state.flight = null;
    const moveStep = Math.max(0.0000012, state.altitude * 0.028);
    const cLat = Math.cos(state.lat), sLat = Math.sin(state.lat);
    const cLon = Math.cos(state.lon), sLon = Math.sin(state.lon);
    let up = [cLat * cLon, sLat, cLat * sLon];
    if (state.keysDown.has("ArrowUp")) up = v3Add(up, v3Scale(state.lastCam.hNorth, moveStep));
    if (state.keysDown.has("ArrowDown")) up = v3Add(up, v3Scale(state.lastCam.hNorth, -moveStep));
    if (state.keysDown.has("ArrowRight")) up = v3Add(up, v3Scale(state.lastCam.hEast, moveStep));
    if (state.keysDown.has("ArrowLeft")) up = v3Add(up, v3Scale(state.lastCam.hEast, -moveStep));
    const nextUp = v3Norm(up);
    state.lat = Math.asin(Math.max(-0.9999, Math.min(0.9999, nextUp[1])));
    state.lon = Math.atan2(nextUp[2], nextUp[0]);
  }

  stepFlight();

  if (state.autoRotate && !state.dragging) {
    const dayHours = state.params ? state.params.planet.rotation_hours : 24;
    const spin = Math.max(0.25, Math.min(3.0, 24 / dayHours));
    const rotSpeed = 0.0018 * spin * Math.min(1.0, state.altitude / 1.2);
    state.lon -= rotSpeed;
  }

  // Textures of about 10, 70 & 550 m, whatever the size of the planet
  const cellM = (0.7854 * state.params.planet.radius_km * 1000) / 32768;
  const repeat = 2 ** Math.max(1, Math.round(Math.log2(cellM / 10)));
  const time = performance.now() / 1000;
  updateWaves(time, [64, 8, 1].map((n) => (n * cellM) / repeat));

  const reliefExag = getReliefExag();
  const cam = buildFreeCamera(reliefExag);
  state.lastCam = cam;

  const aspect = canvas.width / Math.max(1, canvas.height);
  const near = Math.max(0.00000018, Math.min(0.05, state.altitude * 0.03));
  const far = Math.max(1.8, cam.camR + 3.0);
  const proj = mat4Perspective((42 * Math.PI) / 180, aspect, near, far);
  const viewProjRot = mat4Mul(proj, cam.viewRot);

  readSight();
  const drawList = updateTiles(cam, aspect, reliefExag);
  stitchTiles(drawList);
  const tan = Math.tan((21 * Math.PI) / 180), perMetre = (1.9 * 32768) / (0.7854 * state.params.planet.radius_km * 1000);
  lifts.prepare(drawList, cam, reliefExag, { repeats: [repeat, repeat / 8, repeat / 64], perMetre, cellM, tan: [tan * aspect, tan] });
  if (state.pendingQueue.length && !sight.waiting && !isCut() && performance.now() > sight.next) {
    sight.next = performance.now() + SIGHT_MS;
    drawSight(drawList, viewProjRot, cam, reliefExag);
  }
  let lowest = Infinity;
  for (const item of drawList) lowest = Math.min(lowest, item.entry.minH);
  state.lowestGround = Number.isFinite(lowest) ? Math.min(0.0, lowest) : -0.047;

  frame.begin({ cam, aspect, drawList, reliefExag, viewProjRot, near, far, tan: [tan * aspect, tan], time, natural: state.view.layer === "physical" ? 1 : 0 });

  gl.useProgram(program);
  gl.bindVertexArray(patchGrid.vao);
  gl.uniformMatrix4fv(loc.uViewProjRot, false, viewProjRot);
  const placeTile = (item) => {
    const mid = cubeToSphere(item.face, item.u0 + 0.5 * item.step, item.v0 + 0.5 * item.step);
    gl.uniform3f(loc.uCenter, mid[0], mid[1], mid[2]);
    gl.uniform3f(loc.uFromCam, mid[0] - cam.camPos[0], mid[1] - cam.camPos[1], mid[2] - cam.camPos[2]);
  };
  gl.uniform1f(loc.uReliefScale, reliefExag);
  gl.uniform3f(loc.uLightDir, cam.lightDir[0], cam.lightDir[1], cam.lightDir[2]);
  gl.uniform1f(loc.uAtmoStrength, Math.min(1.0, state.altitude / 0.35));
  gl.uniform1i(loc.uTex, 0);
  gl.uniform1i(loc.uRocks, 1);
  gl.uniform1i(loc.uMatColor, 2);
  gl.uniform1i(loc.uMatShape, 3);
  gl.uniform1i(loc.uKinds, 4);
  gl.uniform1i(loc.uSpace, 5);
  gl.uniform1i(loc.uLight, 8);
  gl.uniform1i(loc.uShore, 9);
  nearSun.lend(program);
  if (beds.version !== state.version) loadBeds();
  gl.uniform1i(loc.uColumns, 6);
  gl.uniform1iv(loc.uBedRows, beds.rows);
  gl.uniform1f(loc.uBedCell, beds.cell);
  gl.activeTexture(gl.TEXTURE6);
  gl.bindTexture(gl.TEXTURE_2D, beds.texture);
  gl.uniform3fv(loc.uMatMean, materials.mean);
  gl.uniform2fv(loc.uMatDull, materials.dull);
  gl.uniform1iv(loc.uMatLarge, LARGE_LAYERS);
  gl.uniform3f(loc.uMatScale, repeat, repeat / 8, repeat / 64);
  gl.uniform1f(loc.uNatural, state.view.layer === "physical" ? 1.0 : 0.25);
  gl.activeTexture(gl.TEXTURE2);
  gl.bindTexture(gl.TEXTURE_2D_ARRAY, materials.color);
  gl.activeTexture(gl.TEXTURE3);
  gl.bindTexture(gl.TEXTURE_2D_ARRAY, materials.shape);
  gl.uniform1f(loc.uNight, state.showAxis ? 1.0 : 0.0);
  gl.uniform3f(loc.uCut, Math.cos(cutaway.lon), Math.sin(cutaway.lon), isCut() ? 1.0 : 0.0);
  const showSea = seaIsDrawn(state.view.layer, reliefExag);
  gl.uniform1f(loc.uSea, showSea ? 1.0 : 0.0);
  gl.uniform1f(loc.uPerMetre, perMetre);
  gl.uniform1f(loc.uCellM, cellM);
  // Half as many steps on modest cards; other maps than the physical one stay flat.
  gl.uniform1f(loc.uDeep, state.view.layer === "physical" && reliefExag > 0 ? QUALITY / 2 : 0.0);

  for (const item of drawList) {
    gl.uniform1i(loc.uFace, item.face);
    placeTile(item);
    gl.uniform2f(loc.uOrigin, item.u0, item.v0);
    gl.uniform1f(loc.uStep, item.step);
    // Reduced here, in double precision, so that the finest details stay sharp
    gl.uniform2f(loc.uDetail, ((item.u0 + 1) * 32768) % 1024, ((item.v0 + 1) * 32768) % 1024);
    gl.uniform1f(loc.uWireframe, 0.0);
    gl.uniform1f(loc.uSatellite, state.satellite && item.entry.space ? 1.0 : 0.0);
    gl.activeTexture(gl.TEXTURE4);
    gl.bindTexture(gl.TEXTURE_2D, item.entry.kinds || noKinds);
    gl.activeTexture(gl.TEXTURE5);
    gl.bindTexture(gl.TEXTURE_2D, item.entry.space || noRocks);
    gl.activeTexture(gl.TEXTURE8);
    gl.bindTexture(gl.TEXTURE_2D, item.entry.light || noRocks);
    gl.activeTexture(gl.TEXTURE9);
    gl.bindTexture(gl.TEXTURE_2D, item.entry.shore || noRocks);
    gl.uniform1f(loc.uSteep, item.entry.light ? drawnSteepness(reliefExag) : 0.0);
    const spacing = (item.step * 0.7854 * radiusKm * 1000) / TILE_LAST;
    gl.uniform3f(loc.uMesh, FINE_REACH, item.fine ? spacing / 2 ** FINE_DEPTH : spacing, spacing);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, item.entry.rocks || noRocks);

    gl.bindBuffer(gl.ARRAY_BUFFER, item.entry.heightBuf);
    gl.enableVertexAttribArray(2);
    gl.vertexAttribPointer(2, 3, gl.FLOAT, false, 16, 0);
    gl.enableVertexAttribArray(3);
    gl.vertexAttribPointer(3, 1, gl.FLOAT, false, 16, 12);

    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, item.entry.tex);

    lifts.draw(loc, item);

    if (state.wireframe) {
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
      gl.uniform1f(loc.uWireframe, 1.0);
      lifts.draw(loc, item, gl.LINES);
      gl.disable(gl.BLEND);
    }
  }

  gl.activeTexture(gl.TEXTURE0);
  drawCutaway(viewProjRot, cam);
  drawScatter(drawList.scatter, viewProjRot, cam, reliefExag);
  frame.solid();
  if (showSea) drawWater(drawList, { cam, viewProjRot, reliefExag, near, far, tan: [tan * aspect, tan], time, cellM, repeat });

  // Render animated 3D spherical wind streamlines when Winds layer or Flux d'air overlay is active
  if (state.windOverlay || state.layer === "winds") {
    stepAndDrawStreamlines(FLOWS.wind, viewProjRot, cam, reliefExag);
  }
  if (state.currentOverlay || state.layer === "currents") {
    stepAndDrawStreamlines(FLOWS.current, viewProjRot, cam, reliefExag);
  }

  if (state.showAxis && state.altitude > 0.05) drawAxis(viewProjRot, cam);

  frame.end();
  drawBrush(cam, reliefExag, drawList);

  if (state.frameCounter % 8 === 0) {
    updateLodHud(drawList, cam);
  }

  requestAnimationFrame(renderLoop);
}

// ---------------- UI & Pipeline State ----------------
function setToast(msg) {
  const el = document.getElementById("statusToast");
  if (!msg) el.classList.add("hidden");
  else {
    el.textContent = msg;
    el.classList.remove("hidden");
  }
}

// The lowest & highest altitudes that a click can find. `stats` only has the means of whole cells.
async function fetchExtremes() {
  const [min, max] = ["statMinElev", "statMaxElev"].map((id) => document.getElementById(id));
  min.textContent = max.textContent = "…";
  const res = await fetch("/api/extremes");
  const found = res.ok ? await res.json() : null;
  // Another world has been made meanwhile: its own search fills them.
  if (found?.version !== state.version) return;
  min.textContent = `${Math.round(found.min_elevation_m)} m`;
  max.textContent = `+${Math.round(found.max_elevation_m)} m`;
}

function updateStatsUI(stats, extremes = true) {
  document.getElementById("statCells").textContent = stats.cell_count.toLocaleString("fr-FR");
  document.getElementById("statRes").textContent = `~${Math.round(stats.avg_cell_km)} km`;
  const radius = state.params ? state.params.planet.radius_km : EARTH_RADIUS_KM;
  document.getElementById("statRadius").textContent = formatRadius(radius);
  document.getElementById("statArea").textContent =
    `${Math.round((4 * Math.PI * radius * radius) / 1e6).toLocaleString("fr-FR")} M km²`;
  document.getElementById("statLand").textContent = `${(stats.land_fraction * 100).toFixed(1)}%`;
  document.getElementById("statTemp").textContent = `${stats.mean_temp_c.toFixed(1)} °C`;
  if (extremes) fetchExtremes();
  document.getElementById("statTotalMs").textContent = `${stats.total_ms.toFixed(1)} ms`;

  const list = document.getElementById("pipelineList");
  list.innerHTML = "";
  for (const s of stats.stages) {
    const row = document.createElement("div");
    row.className = "stage-row";
    row.innerHTML = `
      <span>${s.stage}</span>
      <span class="stage-right">
        <span>${s.duration_ms.toFixed(1)} ms</span>
        <span class="badge ${s.cache_hit ? "badge-hit" : "badge-calc"}">${s.cache_hit ? "CACHE" : "CALC"}</span>
      </span>
    `;
    list.appendChild(row);
  }
}

function formatSeason(v) {
  const n = Number(v);
  if (Math.abs(n) < 0.08) return "Équinoxe";
  if (n > 0) return n > 0.75 ? "Été Nord" : `Printemps/Été N (+${Math.round(n * 100)}%)`;
  return n < -0.75 ? "Été Sud" : `Été Sud (${Math.round(n * 100)}%)`;
}

function syncControlsFromParams(p) {
  document.getElementById("presetSelect").value = p.preset;
  document.getElementById("seedInput").value = p.seed;
  document.getElementById("subdivSelect").value = String(p.mesh.subdivision);

  document.getElementById("plateCount").value = p.tectonics.plate_count;
  document.getElementById("plateCountVal").textContent = p.tectonics.plate_count;

  document.getElementById("contRatio").value = p.tectonics.continental_ratio;
  document.getElementById("contRatioVal").textContent = `${Math.round(p.tectonics.continental_ratio * 100)}%`;

  document.getElementById("supercontinentCycle").value = p.tectonics.supercontinent_cycle;
  document.getElementById("supercontinentCycleVal").textContent = `${Math.round(p.tectonics.supercontinent_cycle * 100)}%`;

  document.getElementById("driftMyr").value = p.tectonics.drift_myr;
  document.getElementById("driftMyrVal").textContent = `${Math.round(p.tectonics.drift_myr)} Ma`;
  const tlSlider = document.getElementById("timelineSlider");
  const tlVal = document.getElementById("timelineVal");
  if (tlSlider) tlSlider.value = p.tectonics.drift_myr;
  if (tlVal) tlVal.textContent = `${Math.round(p.tectonics.drift_myr)} Ma`;

  document.getElementById("hotspotCount").value = p.tectonics.hotspot_count;
  document.getElementById("hotspotCountVal").textContent = `${p.tectonics.hotspot_count}`;

  document.getElementById("radiusKm").value = p.planet.radius_km;
  document.getElementById("radiusKmVal").textContent = formatRadius(p.planet.radius_km);
  syncRadiusPreset(p.planet.radius_km);

  document.getElementById("landFraction").value = p.planet.land_fraction;
  document.getElementById("landFractionVal").textContent = `${Math.round(p.planet.land_fraction * 100)}%`;

  document.getElementById("orogenyStrength").value = p.tectonics.orogeny_strength;
  document.getElementById("orogenyStrengthVal").textContent = p.tectonics.orogeny_strength.toFixed(2);

  document.getElementById("reliefRoughness").value = p.tectonics.relief_roughness;
  document.getElementById("reliefRoughnessVal").textContent = p.tectonics.relief_roughness.toFixed(2);

  const erosion = { strength: 1, glacial: 1, thermal: 1, coupling_passes: 2, ...p.erosion };
  document.getElementById("erosionStrength").value = erosion.strength;
  document.getElementById("erosionStrengthVal").textContent = `${Math.round(erosion.strength * 100)}%`;
  document.getElementById("erosionGlacial").value = erosion.glacial;
  document.getElementById("erosionGlacialVal").textContent = `${Math.round(erosion.glacial * 100)}%`;
  document.getElementById("erosionThermal").value = erosion.thermal;
  document.getElementById("erosionThermalVal").textContent = `${Math.round(erosion.thermal * 100)}%`;
  document.getElementById("couplingPasses").value = String(erosion.coupling_passes);

  document.getElementById("rotationHours").value = p.planet.rotation_hours;
  document.getElementById("rotationHoursVal").textContent = `${Math.round(p.planet.rotation_hours)} h`;

  const atmo = p.atmosphere || { season_phase: 0, pressure_contrast: 1, orographic_strength: 1, moisture_transport: 1 };
  document.getElementById("seasonPhase").value = atmo.season_phase;
  document.getElementById("seasonPhaseVal").textContent = formatSeason(atmo.season_phase);

  document.getElementById("pressureContrast").value = atmo.pressure_contrast;
  document.getElementById("pressureContrastVal").textContent = `${Math.round(atmo.pressure_contrast * 100)}%`;

  document.getElementById("orographicStrength").value = atmo.orographic_strength;
  document.getElementById("orographicStrengthVal").textContent = `${Math.round(atmo.orographic_strength * 100)}%`;

  document.getElementById("axialTilt").value = p.planet.axial_tilt_deg;
  document.getElementById("axialTiltVal").textContent = `${p.planet.axial_tilt_deg.toFixed(1)}°`;

  document.getElementById("tempOffset").value = p.climate.temp_offset_c;
  const sign = p.climate.temp_offset_c >= 0 ? "+" : "";
  document.getElementById("tempOffsetVal").textContent = `${sign}${p.climate.temp_offset_c.toFixed(1)} °C`;

  document.getElementById("moistureScale").value = p.climate.moisture_scale;
  document.getElementById("moistureScaleVal").textContent = `${Math.round(p.climate.moisture_scale * 100)}%`;

  showSketchState(p);
}

// Shows the known body of this radius, if any.
function syncRadiusPreset(km) {
  const select = document.getElementById("radiusPreset");
  const known = [...select.options].find((o) => o.value && Number(o.value) === Math.round(km));
  select.value = known ? known.value : "";
}

function readParamsFromControls() {
  const p = structuredClone(state.params);
  p.seed = document.getElementById("seedInput").value.trim() || "terra-001";
  p.preset = document.getElementById("presetSelect").value;
  p.mesh.subdivision = parseInt(document.getElementById("subdivSelect").value, 10);
  p.tectonics.plate_count = parseInt(document.getElementById("plateCount").value, 10);
  p.tectonics.continental_ratio = parseFloat(document.getElementById("contRatio").value);
  p.tectonics.supercontinent_cycle = parseFloat(document.getElementById("supercontinentCycle").value);
  p.tectonics.drift_myr = parseFloat(document.getElementById("driftMyr").value);
  p.tectonics.hotspot_count = parseInt(document.getElementById("hotspotCount").value, 10);
  p.planet.radius_km = parseFloat(document.getElementById("radiusKm").value);
  p.planet.land_fraction = parseFloat(document.getElementById("landFraction").value);
  p.tectonics.orogeny_strength = parseFloat(document.getElementById("orogenyStrength").value);
  p.tectonics.relief_roughness = parseFloat(document.getElementById("reliefRoughness").value);
  p.erosion = {
    strength: parseFloat(document.getElementById("erosionStrength").value),
    glacial: parseFloat(document.getElementById("erosionGlacial").value),
    thermal: parseFloat(document.getElementById("erosionThermal").value),
    coupling_passes: parseInt(document.getElementById("couplingPasses").value, 10),
  };
  p.planet.rotation_hours = parseFloat(document.getElementById("rotationHours").value);
  if (!p.atmosphere) p.atmosphere = { season_phase: 0, pressure_contrast: 1, orographic_strength: 1, moisture_transport: 1 };
  p.atmosphere.season_phase = parseFloat(document.getElementById("seasonPhase").value);
  p.atmosphere.pressure_contrast = parseFloat(document.getElementById("pressureContrast").value);
  p.atmosphere.orographic_strength = parseFloat(document.getElementById("orographicStrength").value);
  p.planet.axial_tilt_deg = parseFloat(document.getElementById("axialTilt").value);
  p.climate.temp_offset_c = parseFloat(document.getElementById("tempOffset").value);
  p.climate.moisture_scale = parseFloat(document.getElementById("moistureScale").value);
  return p;
}

// `true` once the new world is there. One is made at a time: what is asked meanwhile waits, then only the newest
// settings are used. The server would make all the worlds asked for, in any order.
let making = null, waiting = null;
function generateWorld() {
  if (!making) return (making = makeWorld(readParamsFromControls()).finally(() => { making = null; }));
  waiting ??= making.catch(() => {}).then(() => {
    waiting = null;
    return generateWorld();
  });
  return waiting;
}

// Exactly the world of these settings: the sliders would round them, and give another one.
async function remakeWorld(params) {
  while (making || waiting) await (waiting ?? making).catch(() => {});
  const before = state.params;
  state.params = params;
  syncControlsFromParams(params);
  let done = false;
  try {
    done = await (making = makeWorld(params).finally(() => { making = null; }));
  } finally {
    if (!done && state.params === params) {
      state.params = before;
      syncControlsFromParams(before);
    }
  }
  return done;
}

const askWorld = (params, how = "") => fetch(`/api/generate${how}`, {
  method: "POST",
  headers: { "Content-Type": "application/json" },
  body: JSON.stringify(params),
});

async function makeWorld(params) {
  setToast("Simulation…");
  try {
    const base = state.params;
    const res = await askWorld(params, "?draft=1");
    if (!res.ok) {
      const { error } = await res.json().catch(() => ({}));
      stopTimelinePlayback();
      alert(`Génération impossible :\n\n${error ?? `erreur ${res.status}`}`);
      return false;
    }
    const data = await res.json();
    // A preset or a sketch chosen meanwhile is for the next world.
    if (state.params === base) state.params = data.params;
    showWorld(data);
    showSketchState(data.params);
    return true;
  } finally {
    setToast(null);
  }
}

// Settings of the world on screen, and whether it has been sculpted since it is there
let worldShown = null, sculpted = false;
const planetOf = ({ edits, ...planet }) => JSON.stringify(planet);

// `edited` if it only comes from a stroke of this window.
function showWorld({ params, version, stats, draft }, edited = false) {
  const same = worldShown && planetOf(worldShown) === planetOf(params);
  const strokes = same ? changedStrokes(worldShown.edits, params.edits) : [];
  sculpted = same && (sculpted || strokes.length > 0);
  worldShown = params;
  // Once rivers have followed, anything may have moved a little.
  const near = strokes.length ? draft || !strokes.some(({ tool }) => ["raise", "smooth", "rough", "lake"].includes(tool)) : edited;
  if (sculpted) keepTiles(version, near ? touchedBy(strokes, params.planet.radius_km) : () => true);
  else state.version = version;
  // A search among all summits would be too long after each stroke.
  const pending = document.getElementById("statMaxElev").textContent === "…";
  updateStatsUI(stats, edited || strokes.length ? pending && !draft && !brush.stroke : true);
  if (!strokes.length && !edited) fetchFlowFields();
  showEdits(params);
  if (draft) (sculpted ? refineLater : refineWorld)(params, version);
}

// A world on cells of 10 km takes half a minute: the same one on cells of 60 km is shown meanwhile. The server gives
// up as soon as another world is asked for, and only refines the world it shows.
let refinements = 0;
async function refineWorld(params, version) {
  const turn = ++refinements;
  const note = document.getElementById("refineNote");
  note.textContent = sculpted ? "Les cours d'eau s'adaptent au relief…" : "Affinage à 10 km…";
  note.classList.remove("hidden");
  try {
    const res = await askWorld(params, `?of=${version}`);
    const world = res.ok ? await res.json() : null;
    if (world && state.version === version) showWorld(world);
    // Another window may have asked for the same one first.
    else if (res.status === 409) await followWorld();
  } catch { /* the draft stays */ } finally {
    if (turn === refinements) note.classList.add("hidden");
  }
}

function adoptWorld(world) {
  // The same world in more detail must not undo what is being typed.
  if (JSON.stringify(world.params) !== JSON.stringify(state.params)) {
    // Nor the strokes on their way.
    state.params = brush.sending || brush.stroke ? withEdits(world.params, brush.edits) : world.params;
    syncControlsFromParams(world.params);
  }
  showWorld(world);
}

// All windows share the world of the server: shows the one that another window has made.
let following = null;
function followWorld() {
  if (making) return;
  return (following ??= (async () => {
    try {
      const res = await fetch("/api/state");
      const world = res.ok ? await res.json() : null;
      if (world && !making && world.version !== state.version) adoptWorld(world);
    } catch { /* the next tile refused asks again */ } finally {
      following = null;
    }
  })());
}

function scheduleGenerate(delayMs = 90) {
  clearTimeout(state.debounceTimer);
  state.debounceTimer = setTimeout(generateWorld, delayMs);
}

// ---------------- Ray-Sphere Click Probe (Free Camera) ----------------
// Ground drawn under a point of the screen: its direction from the center of the planet & its distance
// from the camera, or null in the sky
function groundAtClientPos(clientX, clientY) {
  const cam = state.lastCam;
  if (!cam) return null;
  const rect = canvas.getBoundingClientRect();
  const nx = ((clientX - rect.left) / rect.width) * 2 - 1;
  const ny = 1 - ((clientY - rect.top) / rect.height) * 2;

  const aspect = rect.width / Math.max(1, rect.height);
  const tanHalf = Math.tan(((42 * Math.PI) / 180) * 0.5);
  const rayDir = v3Norm(
    v3Add(
      v3Add(cam.camFwd, v3Scale(cam.camRight, nx * aspect * tanHalf)),
      v3Scale(cam.camUp, ny * tanHalf)
    )
  );

  // Follow the ray down to the ground that is drawn, mountains included
  const exag = getReliefExag();
  const above = (t) => {
    const p = v3Add(cam.camPos, v3Scale(rayDir, t));
    const r = Math.hypot(p[0], p[1], p[2]);
    return r - 1.0 - sampleSurfaceDisp(v3Scale(p, 1.0 / r), exag);
  };
  const top = 1.0 + 0.05 * exag;
  const b = v3Dot(cam.camPos, rayDir);
  const reach = (r) => b * b - v3Dot(cam.camPos, cam.camPos) + r * r;
  if (reach(top) < 0) return null;
  let near = Math.max(0, -b - Math.sqrt(reach(top)));
  const deepest = reach(1.0 - 0.05 * exag);
  // Looking up (b > 0), the deepest ground is behind the camera, and so may be the whole planet
  const far = deepest > 0 && b < 0 ? -b - Math.sqrt(deepest) : -b + Math.sqrt(reach(top));
  if (far <= 0) return null;
  let hitT = null;
  const steps = 400;
  for (let i = 1; i <= steps; i++) {
    const t = near + ((far - near) * i) / (steps - i + 1);
    if (above(t) <= 0) {
      let lo = near, hi = t;
      for (let k = 0; k < 40; k++) {
        const mid = 0.5 * (lo + hi);
        if (above(mid) > 0) lo = mid;
        else hi = mid;
      }
      hitT = hi;
      break;
    }
    near = t;
  }
  if (hitT === null) return null;
  return { dir: v3Norm(v3Add(cam.camPos, v3Scale(rayDir, hitT))), distance: hitT };
}

async function probeAtClientPos(clientX, clientY) {
  const ground = groundAtClientPos(clientX, clientY);
  if (!ground) return;
  const hit = ground.dir;
  const latDeg = Math.asin(Math.max(-1, Math.min(1, hit[1]))) * (180 / Math.PI);
  const lonDeg = Math.atan2(hit[2], hit[0]) * (180 / Math.PI);
  if (inCut(hit)) return;

  const res = await fetch(`/api/probe?lat=${latDeg.toFixed(7)}&lon=${lonDeg.toFixed(7)}`);
  const d = await res.json();
  const hotspotRow =
    d.hotspot_lift_m > 120
      ? `<div class="probe-row"><span>Point chaud</span><strong>+${Math.round(d.hotspot_lift_m)} m (Volcanisme)</strong></div>`
      : "";
  const erosionM = Math.round(d.erosion_m);
  const erosionRow =
    d.elevation_m > 0 && erosionM !== 0
      ? `<div class="probe-row"><span>Érosion</span><strong>${erosionM > 0 ? `+${erosionM} m (Sédiments)` : `${erosionM} m (Creusé)`} <small>(région)</small></strong></div>`
      : "";
  const row = (label, value) => `<div class="probe-row"><span>${label}</span><strong>${value}</strong></div>`;
  const signed = (v) => `${v >= 0 ? "+" : ""}${v.toFixed(1)} °C`;
  const seaRows =
    d.elevation_m <= 0
      ? row("Mer en surface", `${d.sst_c.toFixed(1)} °C (${signed(d.sea_heat_c)} par les courants)`) +
        row("Courant", `${d.current_ms.toFixed(2)} m/s ${d.current_dir_label}`) +
        (d.upwelling > 0.15 ? row("Upwelling", `Eau froide profonde (${Math.round(d.upwelling * 100)}%)`) : "") +
        (d.sea_ice > 0.02 ? row("Banquise", `${Math.round(d.sea_ice * 100)}%`) : "") +
        (d.fog > 0.4 ? row("Brouillard", "Fréquent") : "")
      : (Math.abs(d.sea_heat_c) > 0.5 ? row("Influence marine", signed(d.sea_heat_c)) : "") +
        (d.fog > 0.4 ? row("Brouillard côtier", "Fréquent, presque sans pluie") : "");
  const lakeRow = d.lake
    ? `<div class="probe-row"><span>Lac</span><strong>${d.lake} • niveau ${Math.round(d.lake_level_m)} m</strong></div>`
    : "";
  const flow = d.discharge_m3s;
  const waterRows =
    d.elevation_m > 0
      ? row("Pluie annuelle", `${Math.round(d.precipitation_mm)} mm`) +
        row("Pente", `${d.slope_deg.toFixed(0)}°`) +
        row("Température annuelle", `${d.annual_temperature_c.toFixed(1)} °C (écart été – hiver : ${d.thermal_range_c.toFixed(0)} °C)`) +
        (d.landform ? row("Paysage", d.landform) : "") +
        (d.strahler > 0
          ? row("Rivière", `${flow < 10 ? flow.toFixed(1) : Math.round(flow).toLocaleString("fr-FR")} m³/s • ordre de Strahler ${d.strahler}`)
          : "")
      : "";
  const percent = (v) => `${Math.round(v * 100)}%`;
  const g = d.ground;
  const groundRows = g
    ? row("Climat (Köppen)", `${g.koppen} • ${g.koppen_label}`) +
      row("Sol", g.soil) +
      row("Couvert végétal", `Arbres ${percent(g.trees)} • herbes ${percent(g.grass)} • nu ${percent(Math.max(0, 1 - g.trees - g.grass))}`) +
      row("Production végétale", `${Math.round(g.productivity_g_m2)} g/m²/an`) +
      row("Neiges éternelles", g.permanent_snow ? "Oui" : `Au-dessus de ${(Math.round(g.snowline_m / 50) * 50).toLocaleString("fr-FR")} m`) +
      (g.permafrost ? row("Pergélisol", `${g.permafrost} • dégel d'été ${g.active_layer_m.toFixed(1)} m`) : "")
    : "";
  const coralRow = d.corals
    ? row("Récif corallien", d.corals.reef > 0.5 ? "Présent" : d.corals.suitable > 0.5 ? "Eau favorable, trop profonde" : "Conditions défavorables") +
      (d.corals.sediment_mg_l > 1 ? row("Turbidité", `${d.corals.sediment_mg_l.toFixed(0)} mg/l (boue des fleuves)`) : "")
    : "";
  const windKmh = Math.round(d.wind_speed_ms * 3.6);
  const oroRow =
    Math.abs(d.orographic_precip) > 0.14
      ? `<div class="probe-row"><span>Orographie</span><strong>${
          d.orographic_precip > 0
            ? `Versant au vent (+${Math.round(d.orographic_precip * 100)}%)`
            : `Ombre pluviométrique (${Math.round(d.orographic_precip * 100)}%)`
        }</strong></div>`
      : "";

  document.getElementById("probeContent").className = "probe-table";
  document.getElementById("probeContent").innerHTML = `
    <div class="probe-row"><span>Coordonnées</span><strong>${d.lat_deg.toFixed(4)}°, ${d.lon_deg.toFixed(4)}°</strong></div>
    <div class="probe-row"><span>Biome (annuel)</span><strong>${d.biome}</strong></div>
    <div class="probe-row"><span>Altitude</span><strong>${Math.round(d.elevation_m)} m</strong></div>
    ${rockRows(d.rock)}
    ${groundRows}
    ${coralRow}
    ${erosionRow}
    ${waterRows}
    ${lakeRow}
    ${seaRows}
    <div class="probe-row"><span>Plaque</span><strong>#${d.plate_id} (${d.is_continental ? "Continentale" : "Océanique"})</strong></div>
    <div class="probe-row"><span>Régime</span><strong>${d.boundary_type} <small>(région)</small></strong></div>
    <div class="probe-row"><span>Croûte</span><strong>${d.crust_thickness_km.toFixed(1)} km • ${Math.round(d.crust_age_myr)} Ma <small>(région)</small></strong></div>
    ${hotspotRow}
    <div class="probe-row"><span>Pression</span><strong>${d.pressure_hpa.toFixed(1)} hPa</strong></div>
    <div class="probe-row"><span>Vent</span><strong>${windKmh} km/h (${d.wind_speed_ms.toFixed(1)} m/s) ${d.wind_dir_label}</strong></div>
    <div class="probe-row"><span>Circulation</span><strong>${d.wind_zone}</strong></div>
    ${oroRow}
    <div class="probe-row"><span>Température (saison)</span><strong>${d.temperature_c.toFixed(1)} °C</strong></div>
    <div class="probe-row"><span>Humidité (saison)</span><strong>${Math.round(d.moisture * 100)}%</strong></div>
  `;
}

// ---------------- Double-Click Zoom ----------------
const MIN_ALTITUDE = 0.0000008; // ~5 m above valley floor / cliff rim
const MAX_ALTITUDE = 3.5; // ~22,300 km
const FLIGHT_ZOOM = 4; // how many times closer to the point a double click brings the camera
const FLIGHT_MS = 700;

function flyToClientPos(clientX, clientY) {
  const ground = groundAtClientPos(clientX, clientY);
  if (!ground || inCut(ground.dir)) return;
  // The planet would carry the point away
  setAutoRotate(false);
  const cLat = Math.cos(state.lat);
  state.flight = {
    elapsed: 0,
    last: performance.now(),
    fromDir: [cLat * Math.cos(state.lon), Math.sin(state.lat), cLat * Math.sin(state.lon)],
    toDir: ground.dir,
    fromAlt: state.altitude,
    // From the real distance of the point, which may be a far mountain seen from near the ground
    toAlt: Math.max(MIN_ALTITUDE, Math.min(MAX_ALTITUDE, ground.distance / FLIGHT_ZOOM)),
  };
}

function stepFlight() {
  const f = state.flight;
  if (!f) return;
  // A slow frame, while tiles arrive, delays the flight rather than making it jump
  const now = performance.now();
  f.elapsed += Math.min(40, now - f.last);
  f.last = now;
  const t = Math.min(1, f.elapsed / FLIGHT_MS);
  const ease = t * t * (3 - 2 * t);
  const ratio = f.toAlt / f.fromAlt;
  state.altitude = f.fromAlt * ratio ** ease;
  // The aim moves along with the altitude, so that the camera goes straight to the point
  const moved = Math.abs(ratio - 1) > 0.001 ? (1 - ratio ** ease) / (1 - ratio) : ease;
  const dir = v3Norm(v3Add(v3Scale(f.fromDir, 1 - moved), v3Scale(f.toDir, moved)));
  state.lat = Math.asin(Math.max(-0.9999, Math.min(0.9999, dir[1])));
  state.lon = Math.atan2(dir[2], dir[0]);
  if (t >= 1) state.flight = null;
}

// ---------------- Free 3-Axis Pointer, Keyboard & 10m Logarithmic Zoom ----------------
canvas.addEventListener("contextmenu", (e) => e.preventDefault());

canvas.addEventListener("pointerdown", (e) => {
  state.flight = null;
  state.dragging = true;
  state.dragMoved = false;
  state.lastX = e.clientX;
  state.lastY = e.clientY;
  if ((brushIsOpen() || globeRuler.on) && (e.button === 1 || brush.hand)) {
    state.dragMode = "pan";
  } else if (e.button === 2 || (e.button === 0 && e.shiftKey)) {
    state.dragMode = "look"; // Yaw (heading) + Pitch (tilt to horizontal)
  } else if (e.button === 1 || (e.button === 0 && e.altKey)) {
    state.dragMode = "roll"; // Roll around camera forward axis
  } else {
    state.dragMode = "pan";  // Move over the globe along camera heading
  }
  canvas.setPointerCapture(e.pointerId);
});

canvas.addEventListener("pointermove", (e) => {
  if (!state.dragging) return;
  const dx = e.clientX - state.lastX;
  const dy = e.clientY - state.lastY;
  if (Math.hypot(dx, dy) > 2) state.dragMoved = true;
  state.lastX = e.clientX;
  state.lastY = e.clientY;

  if (state.dragMode === "look") {
    // Free heading (360°) & pitch (0° nadir -> 90° horizontal -> looking up at peaks & the sky)
    state.heading += dx * 0.005;
    state.pitch = Math.max(0.0, Math.min(highestTilt(), state.pitch - dy * 0.0045));
  } else if (state.dragMode === "roll") {
    state.roll += dx * 0.006;
  } else if (state.lastCam) {
    // Pan along the camera's current horizontal forward/right vectors, scaled smoothly with altitude
    const speed = 0.0036 * Math.min(1.4, Math.max(0.000018, state.altitude));
    const cLat = Math.cos(state.lat), sLat = Math.sin(state.lat);
    const cLon = Math.cos(state.lon), sLon = Math.sin(state.lon);
    const up = [cLat * cLon, sLat, cLat * sLon];
    const move = v3Add(
      v3Scale(state.lastCam.hEast, -dx * speed),
      v3Scale(state.lastCam.hNorth, dy * speed)
    );
    const nextUp = v3Norm(v3Add(up, move));
    state.lat = Math.asin(Math.max(-0.9999, Math.min(0.9999, nextUp[1])));
    state.lon = Math.atan2(nextUp[2], nextUp[0]);
  }
});

canvas.addEventListener("pointerup", (e) => {
  if (!state.dragMoved && state.dragMode === "pan" && !brushIsOpen()) {
    probeAtClientPos(e.clientX, e.clientY);
  }
  state.dragging = false;
  state.dragMode = null;
});

canvas.addEventListener("dblclick", (e) => {
  // With Shift or Alt, the button tilts or rolls the camera
  if (state.dragMoved || e.shiftKey || e.altKey || brushIsOpen()) return;
  flyToClientPos(e.clientX, e.clientY);
});

canvas.addEventListener(
  "wheel",
  (e) => {
    e.preventDefault();
    state.flight = null;
    const factor = Math.exp(e.deltaY * 0.0014);
    state.altitude = Math.max(MIN_ALTITUDE, Math.min(MAX_ALTITUDE, state.altitude * factor));
  },
  { passive: false }
);

window.addEventListener("keydown", (e) => {
  if (e.target && (e.target.tagName === "INPUT" || e.target.tagName === "SELECT")) return;
  state.keysDown.add(e.code);
  if (e.code === "KeyR") {
    state.heading = 0.0;
    state.pitch = 0.0;
    state.roll = 0.0;
  }
});

window.addEventListener("keyup", (e) => {
  state.keysDown.delete(e.code);
});

// ---------------- UI Wiring ----------------
// Legends of the classified layers come from the server, which draws them with the same colors.
async function loadLegends() {
  const res = await fetch("/api/legends");
  if (!res.ok) return;
  const before = document.querySelector(".hud-stack");
  for (const legend of await res.json()) {
    const box = document.createElement("div");
    box.className = "plates-legend hidden";
    box.dataset.legend = legend.layer;
    const title = document.createElement("div");
    title.className = "legend-title";
    title.textContent = legend.title;
    const grid = document.createElement("div");
    grid.className = `legend-grid${legend.items.length > 12 ? " legend-many" : ""}`;
    grid.style.gridTemplateColumns = `repeat(${legend.columns}, auto)`;
    for (const [color, label] of legend.items) {
      const item = document.createElement("span");
      const swatch = document.createElement("i");
      swatch.style.background = `rgb(${color.join(",")})`;
      item.append(swatch, label);
      grid.append(item);
    }
    box.append(title, grid);
    before.before(box);
  }
  updateLayerLegend();
}
loadLegends();

function updateLayerLegend() {
  document.querySelectorAll("[data-legend]").forEach((leg) => {
    leg.classList.toggle("hidden", leg.dataset.legend !== state.layer);
  });
}

document.getElementById("layerTabs").addEventListener("click", (e) => {
  const btn = e.target.closest(".tab");
  if (!btn) return;
  document.querySelectorAll(".tab").forEach((t) => t.classList.remove("active"));
  btn.classList.add("active");
  state.layer = btn.dataset.layer;
  updateLayerLegend();
});

// Live Geological Timeline playback (0 Ma -> 250 Ma)
let timelinePlaying = false;
let timelineBusy = false;
let timelineTimer = null;

function setGeologicalTime(myr, immediate = false) {
  const clamped = Math.max(0, Math.min(250, Math.round(myr / 10) * 10));
  document.getElementById("driftMyr").value = clamped;
  document.getElementById("driftMyrVal").textContent = `${clamped} Ma`;
  document.getElementById("timelineSlider").value = clamped;
  document.getElementById("timelineVal").textContent = `${clamped} Ma`;
  if (immediate) {
    return generateWorld();
  }
  scheduleGenerate(50);
  return Promise.resolve();
}

function stopTimelinePlayback() {
  timelinePlaying = false;
  clearTimeout(timelineTimer);
  const btn = document.getElementById("btnPlayTime");
  if (btn) {
    btn.classList.remove("active");
    btn.textContent = "▶ Évolution";
  }
}

async function stepTimelineLoop() {
  if (!timelinePlaying || timelineBusy) return;
  timelineBusy = true;
  try {
    const cur = parseFloat(document.getElementById("timelineSlider").value) || 0;
    const next = cur >= 250 ? 0 : cur + 10;
    await setGeologicalTime(next, true);
  } finally {
    timelineBusy = false;
  }
  if (timelinePlaying) {
    timelineTimer = setTimeout(stepTimelineLoop, 360);
  }
}

document.getElementById("btnPlayTime").addEventListener("click", () => {
  if (timelinePlaying) {
    stopTimelinePlayback();
  } else {
    timelinePlaying = true;
    const btn = document.getElementById("btnPlayTime");
    btn.classList.add("active");
    btn.textContent = "⏸ Pause";
    stepTimelineLoop();
  }
});

document.getElementById("timelineSlider").addEventListener("input", (e) => {
  stopTimelinePlayback();
  setGeologicalTime(parseFloat(e.target.value), false);
});

document.querySelectorAll(".timeline-jump").forEach((btn) => {
  btn.addEventListener("click", () => {
    stopTimelinePlayback();
    setGeologicalTime(parseFloat(btn.dataset.myr), true);
  });
});

function setAutoRotate(on) {
  state.autoRotate = on;
  document.getElementById("btnAutoRotate").classList.toggle("active", on);
}

document.getElementById("btnAutoRotate").addEventListener("click", () => setAutoRotate(!state.autoRotate));

document.getElementById("btnAxis").addEventListener("click", (e) => {
  state.showAxis = !state.showAxis;
  e.target.classList.toggle("active", state.showAxis);
  document.getElementById("sunSlider").disabled = state.showAxis; // the real sun shines then
});

document.getElementById("sunSlider").addEventListener("input", (e) => {
  state.sunElevation = Number(e.target.value);
  document.getElementById("sunVal").textContent = `${Math.round(state.sunElevation)}°`;
});

document.getElementById("btnClouds").addEventListener("click", (e) => {
  state.clouds = !state.clouds;
  e.target.classList.toggle("active", state.clouds);
});

document.getElementById("btnFog").addEventListener("click", (e) => {
  state.fog = !state.fog;
  e.target.classList.toggle("active", state.fog);
});

document.getElementById("btnRelief3D").addEventListener("click", (e) => {
  state.relief3D = !state.relief3D;
  e.target.classList.toggle("active", state.relief3D);
});

document.getElementById("btnWindOverlay").addEventListener("click", (e) => {
  state.windOverlay = !state.windOverlay;
  e.target.classList.toggle("active", state.windOverlay);
});

document.getElementById("btnCurrentOverlay").addEventListener("click", (e) => {
  state.currentOverlay = !state.currentOverlay;
  e.target.classList.toggle("active", state.currentOverlay);
});

document.getElementById("btnWater").addEventListener("click", (e) => {
  state.showWater = !state.showWater;
  e.target.classList.toggle("active", state.showWater);
});

document.getElementById("btnSatellite").addEventListener("click", (e) => {
  state.satellite = !state.satellite;
  e.target.classList.toggle("active", state.satellite);
});

document.getElementById("btnWireframe").addEventListener("click", (e) => {
  state.wireframe = !state.wireframe;
  e.target.classList.toggle("active", state.wireframe);
});

document.getElementById("btnResetCam").addEventListener("click", () => {
  state.heading = 0.0;
  state.pitch = 0.0;
  state.roll = 0.0;
});

document.getElementById("btnRandomSeed").addEventListener("click", () => {
  if (!dropEdits()) return;
  const words = ["aethel", "gaia", "kronos", "nyx", "solis", "thalassa", "boreas", "atlas"];
  const w = words[Math.floor(Math.random() * words.length)];
  const n = Math.floor(100 + Math.random() * 900);
  document.getElementById("seedInput").value = `${w}-${n}`;
  scheduleGenerate(10);
});

document.getElementById("presetSelect").addEventListener("change", (e) => {
  const found = state.presets.find((p) => p.id === e.target.value);
  if (!found) return;
  if (!dropEdits()) {
    e.target.value = state.params.preset;
    return;
  }
  const p = structuredClone(found.params);
  p.mesh.subdivision = parseInt(document.getElementById("subdivSelect").value, 10);
  state.params = p;
  syncControlsFromParams(p);
  scheduleGenerate(10);
});

const liveSliders = [
  ["plateCount", "plateCountVal", (v) => `${v}`],
  ["contRatio", "contRatioVal", (v) => `${Math.round(v * 100)}%`],
  ["supercontinentCycle", "supercontinentCycleVal", (v) => `${Math.round(v * 100)}%`],
  ["driftMyr", "driftMyrVal", (v) => `${Math.round(v)} Ma`],
  ["hotspotCount", "hotspotCountVal", (v) => `${v}`],
  ["radiusKm", "radiusKmVal", (v) => formatRadius(Number(v))],
  ["landFraction", "landFractionVal", (v) => `${Math.round(v * 100)}%`],
  ["orogenyStrength", "orogenyStrengthVal", (v) => Number(v).toFixed(2)],
  ["reliefRoughness", "reliefRoughnessVal", (v) => Number(v).toFixed(2)],
  ["erosionStrength", "erosionStrengthVal", (v) => `${Math.round(v * 100)}%`],
  ["erosionGlacial", "erosionGlacialVal", (v) => `${Math.round(v * 100)}%`],
  ["erosionThermal", "erosionThermalVal", (v) => `${Math.round(v * 100)}%`],
  ["rotationHours", "rotationHoursVal", (v) => `${Math.round(v)} h`],
  ["seasonPhase", "seasonPhaseVal", (v) => formatSeason(v)],
  ["pressureContrast", "pressureContrastVal", (v) => `${Math.round(v * 100)}%`],
  ["orographicStrength", "orographicStrengthVal", (v) => `${Math.round(v * 100)}%`],
  ["axialTilt", "axialTiltVal", (v) => `${Number(v).toFixed(1)}°`],
  ["tempOffset", "tempOffsetVal", (v) => `${Number(v) >= 0 ? "+" : ""}${Number(v).toFixed(1)} °C`],
  ["moistureScale", "moistureScaleVal", (v) => `${Math.round(v * 100)}%`],
];

for (const [id, valId, fmt] of liveSliders) {
  document.getElementById(id).addEventListener("input", (e) => {
    document.getElementById(valId).textContent = fmt(e.target.value);
    if (id === "radiusKm") syncRadiusPreset(Number(e.target.value));
    if (id === "driftMyr") {
      stopTimelinePlayback();
      const tlSlider = document.getElementById("timelineSlider");
      const tlVal = document.getElementById("timelineVal");
      if (tlSlider) tlSlider.value = e.target.value;
      if (tlVal) tlVal.textContent = `${Math.round(e.target.value)} Ma`;
    }
    scheduleGenerate(80);
  });
}

document.getElementById("radiusPreset").addEventListener("change", (e) => {
  if (!e.target.value) return;
  document.getElementById("radiusKm").value = e.target.value;
  document.getElementById("radiusKmVal").textContent = formatRadius(Number(e.target.value));
  scheduleGenerate(10);
});
document.getElementById("subdivSelect").addEventListener("change", () => scheduleGenerate(10));
document.getElementById("couplingPasses").addEventListener("change", () => scheduleGenerate(10));
document.getElementById("seedInput").addEventListener("change", (e) => {
  if (dropEdits()) scheduleGenerate(10);
  else e.target.value = state.params.seed;
});

// ---------------- Flat Map Modal ----------------
const flatModal = document.getElementById("flatMapModal");
const flatPreviewImg = document.getElementById("flatPreviewImg");
const flatLoading = document.getElementById("flatLoading");
const btnDownloadFlat = document.getElementById("btnDownloadFlat");

async function renderFlatMap() {
  const proj = document.getElementById("flatProj").value;
  const layer = document.getElementById("flatLayer").value;
  const [w, h] = document.getElementById("flatRes").value.split("x");

  flatLoading.classList.remove("hidden");
  try {
    const res = await fetch(
      `/api/flat-map?projection=${encodeURIComponent(proj)}&layer=${encodeURIComponent(layer)}&width=${w}&height=${h}`
    );
    const blob = await res.blob();
    if (state.flatBlobUrl) URL.revokeObjectURL(state.flatBlobUrl);
    state.flatBlobUrl = URL.createObjectURL(blob);
    flatPreviewImg.src = state.flatBlobUrl;
    btnDownloadFlat.href = state.flatBlobUrl;
    btnDownloadFlat.download = `worldforge-${state.params.seed}-${proj}-${layer}.png`;
  } finally {
    flatLoading.classList.add("hidden");
  }
}

document.getElementById("btnFlatMap").addEventListener("click", () => {
  document.getElementById("flatLayer").value = state.layer;
  flatModal.classList.remove("hidden");
  renderFlatMap();
});

document.getElementById("btnRenderFlat").addEventListener("click", renderFlatMap);
document.getElementById("btnCloseModal").addEventListener("click", () => flatModal.classList.add("hidden"));
document.getElementById("modalBackdrop").addEventListener("click", () => flatModal.classList.add("hidden"));

// ---------------- Init ----------------
async function init() {
  const [presetsRes, stateRes] = await Promise.all([
    fetch("/api/presets"),
    fetch("/api/state"),
  ]);
  state.presets = await presetsRes.json();
  const initial = await stateRes.json();

  const sel = document.getElementById("presetSelect");
  for (const p of state.presets) {
    const opt = document.createElement("option");
    opt.value = p.id;
    opt.textContent = `${p.name} — ${p.description}`;
    sel.appendChild(opt);
  }

  adoptWorld(initial);
  requestAnimationFrame(renderLoop);
  await restoreAfterReload();
  await refineOldWorld();
  // Claude (mcp/worldforge.mjs) changes the world without this window: a still view would not find out.
  setInterval(() => { if (!document.hidden && !brush.sending && !brush.stroke) followWorld(); }, 2000);
}

// The first time this version runs, the world that was open on cells of 60 km goes on with cells of 10 km. From then
// on, only the menu tells.
async function refineOldWorld() {
  const key = "worldforge.10km";
  if (localStorage.getItem(key)) return;
  localStorage.setItem(key, "1");
  if (state.params.mesh.subdivision !== 7) return;
  const params = structuredClone(state.params);
  params.mesh.subdivision = 8;
  await remakeWorld(params);
}

// ---------------- Reload ----------------
// What is kept across "Recharger", as in a save: the world and where it was looked at.
const RELOAD_KEY = "worldforge.reload";
const RELOAD_VIEW = ["lat", "lon", "altitude", "heading", "pitch", "roll"];

const currentView = () => ({ layer: state.layer, view: Object.fromEntries(RELOAD_VIEW.map((key) => [key, state[key]])) });

function showView({ layer, view }) {
  for (const key of RELOAD_VIEW) state[key] = view[key];
  document.querySelector(`.tab[data-layer="${layer}"]`)?.click();
}

async function restoreAfterReload() {
  const saved = JSON.parse(sessionStorage.getItem(RELOAD_KEY) || "null");
  if (!saved) return;
  sessionStorage.removeItem(RELOAD_KEY);
  showView(saved);
  if (JSON.stringify(saved.params) !== JSON.stringify(state.params)) {
    await remakeWorld(saved.params);
  }
}

async function reloadApp() {
  const button = document.getElementById("btnReload");
  button.disabled = true;
  setToast("Rechargement… (compilation si le code a changé)");
  try {
    const before = await (await fetch("/api/instance")).json();
    const res = await fetch("/api/reload", { method: "POST", headers: { "X-WorldForge": "reload" } });
    if (!res.ok) {
      const text = await res.text();
      let message = text;
      try { message = JSON.parse(text).error ?? text; } catch {}
      alert(`Rechargement impossible :\n\n${message}`);
      return;
    }
    sessionStorage.setItem(RELOAD_KEY, JSON.stringify({ params: state.params, ...currentView() }));
    if (await res.json()) {
      // Until the next program answers, if only to say that it is computing its world.
      for (;;) {
        await new Promise((done) => setTimeout(done, 200));
        try {
          const next = await fetch("/api/instance", { cache: "no-store" });
          if (next.status === 503 || (next.ok && (await next.json()) !== before)) break;
        } catch {}
      }
    }
    location.reload();
  } finally {
    button.disabled = false;
    setToast(null);
  }
}

document.getElementById("btnReload").addEventListener("click", reloadApp);

// trees.js & geology.js, loaded next, hold what the first frame needs.
document.addEventListener("DOMContentLoaded", init);
