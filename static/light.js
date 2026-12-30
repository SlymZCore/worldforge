// WorldForge — light shared by every shader: units, sun, sky, and the curve of the film.
//
// Colors of the scene are linear & unbounded: 1 is a white wall facing the sun, seen from close. The picture
// is drawn in such colors (see render.js), then developed all at once by the last pass.

const LIGHT_GLSL = `
vec3 toLinear(vec3 c) { return mix(c / 12.92, pow((max(c, 0.0) + 0.055) / 1.055, vec3(2.4)), step(0.04045, c)); }
vec3 toDisplay(vec3 c) { return mix(c * 12.92, 1.055 * pow(max(c, 0.0), vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c)); }
// Curve of the film, and its inverse
vec3 film(vec3 x) { return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0); }
vec3 unfilm(vec3 y) {
  y = clamp(y, 0.0, 0.995);
  vec3 a = 2.51 - 2.43 * y, b = 0.03 - 0.59 * y;
  return (-b + sqrt(b * b + 0.56 * a * y)) / (2.0 * a);
}
// Scene color that ends up as the display color "c": maps & legends, whose colors have a meaning
vec3 fromDisplay(vec3 c) { return unfilm(toLinear(c)); }

// Light of the sun on a surface that faces it, and of the sky on a surface turned to "n" that sees all of it:
// a matte surface of color "a" sends back a * (sunLight * cos + skyLight). Both are fitted at sea level on the air
// of air.js: whiter as the sun is high, red then gone as it sets, the sky holding on for a while.
const float SUN_FORCE = 1.2; // of the sun above the air
vec3 sunLight(vec3 up, vec3 sun) {
  float high = dot(up, sun), h = max(high, 0.0);
  vec3 thick = vec3(0.1189, 0.1874, 0.3329) / (h + vec3(0.014, 0.022, 0.010) * exp(-vec3(6.0, 11.0, 2.0) * h));
  return SUN_FORCE * exp(-thick) * smoothstep(-0.0047, 0.0047, high);
}
vec3 skyAbove(float high) {
  float h = max(high, -0.105), x = h / (h + 0.3);
  return smoothstep(-0.16, -0.10, high) * exp(vec3(-4.562, -4.601, -4.418) + x * (vec3(7.099, 7.545, 7.199) + x * (vec3(-6.465, -6.171, -4.840) + x * (vec3(-2.717, -3.169, -2.524) + x * vec3(5.966, 5.979, 4.342)))));
}
vec3 skyLight(vec3 n, vec3 up, vec3 sun) {
  float high = dot(up, sun), h = max(high, -0.105), x = h / (h + 0.3);
  vec3 above = skyAbove(high);
  // Walls see half of the sky, brighter on the side of the sun, and half of the ground, which sends light back.
  vec3 sunny = above * exp(vec3(0.521, 0.035, -0.412) + x * (vec3(2.958, 1.878, 0.429) + x * (vec3(0.751, 4.376, 4.594) + x * (vec3(-11.261, -9.369, -2.733) + x * (vec3(0.966, -9.367, -10.234) + x * vec3(3.810, 11.085, 6.132))))));
  vec3 dim = above * exp(vec3(-0.594, -0.542, -0.627) + x * (vec3(-0.034, 0.383, 0.489) - x * vec3(0.594, 0.930, 0.739)));
  vec3 below = vec3(0.20, 0.19, 0.17) * (sunLight(up, sun) * max(high, 0.0) + above);
  float rise = dot(n, up), facing = dot(n, sun - up * high) / sqrt(max(1.0 - high * high, 1e-4));
  float level = max(1.0 - rise * rise, 0.0);
  vec3 side = mix(dim, sunny, 0.5 + 0.5 * clamp(facing, -1.0, 1.0)) + 0.5 * below;
  // On clear nights, a trace of starlight
  return side * level + (rise > 0.0 ? above : below) * rise * rise + vec3(0.0010, 0.0014, 0.0026);
}
// Color of the clear sky in the direction "dir", seen from the ground & without the disk of the sun: for reflections
vec3 skyGlow(vec3 dir, vec3 up, vec3 sun) {
  float c = dot(dir, sun);
  vec3 air = 1.0 - exp(-vec3(0.197, 0.329, 0.745) / (max(dot(dir, up), 0.0) + 0.02));
  vec3 dust = vec3(0.0167, 0.0125, 0.0090) * (1.0 + c * c) / pow(1.64 - 1.6 * c, 1.5) * pow(sunLight(up, sun), vec3(0.249, 0.416, 0.544));
  return air * (dust + skyAbove(dot(up, sun)) * vec3(1.766, 1.590, 1.206) * (1.0 + vec3(0.76, 0.44, 0.13) * c * c)) + vec3(0.0010, 0.0014, 0.0026);
}
`;

// Light of the sky that things nearby hide: see occlusion.js, which works it out from the depth of the last picture.
// "rel" is the place seen from the camera, "baked" the share of the sky that uLight already grants it (1 without).
// What comes back multiplies the light of the sky, never that of the sun.
const AMBIENT_GLSL = `
uniform highp sampler2D uOpen; // share of the sky in sight, depth
uniform mat4 uOpenView;
uniform vec4 uOpenMoved; // way of the camera since that picture, and 1 if there is one
uniform float uOpenDepth;
float ambientOpen(vec3 rel, float baked) {
  vec4 at = uOpenView * vec4(rel + uOpenMoved.xyz, 1.0);
  if (uOpenMoved.w < 0.5 || at.w <= 0.0) return 1.0;
  ivec2 last = textureSize(uOpen, 0) - 1;
  vec2 p = (at.xy / at.w * 0.5 + 0.5) * vec2(last + 1) - 0.5, i = floor(p), f = p - i;
  float open = 0.0, total = 0.0, depth = at.w * uOpenDepth;
  for (int k = 0; k < 4; k++) {
    ivec2 o = ivec2(k & 1, k >> 1);
    vec2 t = texelFetch(uOpen, clamp(ivec2(i) + o, ivec2(0), last), 0).xy, near = mix(1.0 - f, f, vec2(o));
    // Only what lies at the same depth, or things would be edged with the shade of others
    float share = (near.x * near.y + 0.002) / (0.004 + abs(t.y / depth - 1.0));
    open += t.x * share;
    total += share;
  }
  open /= total;
  // Both know of cliffs, only the picture knows of trees & stones: what one hides, the other has mostly counted.
  return min(open / max(baked, 0.05), 1.0) * mix(1.0, max(open, baked), 0.35);
}
`;
