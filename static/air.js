// WorldForge — sky & air between the eye and the ground. See render.js.
//
// Air scatters blue light most, dust all colors alike & mostly forward, ozone takes some orange away. Two small
// tables hold how much sunlight gets through the air, and how much light bounces around in it. For each pixel, light
// is then added up along the line of sight, as far as the ground or out into space: the sky, the haze of distances,
// sunsets and the blue line around the planet all come out of the same sum, from the ground to orbit.
// Lengths are in km here. Radiance has the unit of light.js: 1 is a white wall facing a high sun.

const AIR_GLSL = `
uniform float uPlanet; // radius (km)
uniform highp sampler2D uThin, uGlow; // sunlight that gets through (as an optical depth) & light bouncing around
const float AIR_TOP = 100.0; // nothing is left above
const float PI = 3.14159265;
const vec3 BLUE = vec3(5.802e-3, 13.558e-3, 33.1e-3); // light scattered by air per km, at sea level
const float DUST = 0.042, DUST_TAKES = 0.0435; // the same for dust & mist, and what they take away
const vec3 OZONE = vec3(0.42e-3, 1.05e-3, 0.05e-3); // light taken away by ozone. More would turn the horizon pink from space.

// Share of air, dust & ozone at a height
vec3 airAt(float high) {
  high = max(high, 0.0);
  return vec3(exp(-high / 8.0), exp(-high / 1.5), max(0.0, 1.0 - abs(high - 25.0) / 15.0));
}
vec3 takenBy(vec3 air) { return BLUE * air.x + DUST_TAKES * air.y + OZONE * air.z; }
// Height "far" along a line that leaves a height with a slope (cosine from the vertical). Written so that
// a few meters are not lost in the thousands of km of the radius.
float riseAlong(float high, float slope, float far) {
  float r = uPlanet + high, q = far * (2.0 * r * slope + far);
  return high + q / (sqrt(max(r * r + q, 0.0)) + r);
}
// Way to the top of the air
float wayOut(float high, float slope) {
  float b = (uPlanet + high) * slope;
  return -b + sqrt(max(b * b + (AIR_TOP - high) * (2.0 * uPlanet + AIR_TOP + high), 0.0));
}
// Way to the level of the sea, 1e9 if the line misses it
float wayDown(float high, float slope) {
  float b = (uPlanet + high) * slope, c = max(high, 0.0) * (2.0 * uPlanet + high), d = b * b - c;
  return slope < 0.0 && d >= 0.0 ? c / (sqrt(d) - b) : 1e9;
}
// Slope towards the horizon
float skyline(float high) { return -sqrt(max(high, 0.0) * (2.0 * uPlanet + high)) / (uPlanet + high); }
// Sunlight that reaches a height, none once the disk is behind the planet
vec3 sunThrough(float high, float slope) {
  high = clamp(high, 0.0, AIR_TOP);
  float low = skyline(high);
  vec2 at = vec2(sqrt(clamp((slope - low) / (1.0 - low), 0.0, 1.0)), sqrt(high / AIR_TOP));
  vec2 size = vec2(textureSize(uThin, 0));
  return exp(-texture(uThin, (at * (size - 1.0) + 0.5) / size).rgb) * smoothstep(-0.0047, 0.0047, slope - low);
}
vec3 glowAt(float high, float slope) {
  vec2 at = vec2(clamp((slope + 0.4) / 1.4, 0.0, 1.0), sqrt(clamp(high / AIR_TOP, 0.0, 1.0))), size = vec2(textureSize(uGlow, 0));
  return texture(uGlow, (at * (size - 1.0) + 0.5) / size).rgb;
}
`;

// Tables, worked out again when the size of the planet changes
const air = {
  planet: 0,
  thin: frame.target(256, 64),
  glow: frame.target(32, 32),
  thinning: linkProgram(FULLSCREEN_VS, `#version 300 es
precision highp float;
in vec2 vUV;
out vec4 outColor;
${AIR_GLSL}
void main() {
  vec2 size = vec2(256.0, 64.0), at = (vUV * size - 0.5) / (size - 1.0);
  float high = AIR_TOP * at.y * at.y, low = skyline(high), slope = low + (1.0 - low) * at.x * at.x;
  float out_ = wayOut(high, slope), from = 0.0;
  vec3 taken = vec3(0.0);
  // Seen from high up, the thickest air is halfway.
  float deepest = clamp(-(uPlanet + high) * slope / max(out_, 1e-3), 0.0, 1.0);
  float turn = sqrt(deepest) / (sqrt(deepest) + sqrt(1.0 - deepest) + 1e-6);
  for (int i = 0; i < 160; i++) {
    float x = (float(i) + 1.0) / 160.0;
    float to = out_ * (x < turn ? deepest * (1.0 - pow(1.0 - x / turn, 2.0)) : deepest + (1.0 - deepest) * pow((x - turn) / (1.0 - turn), 2.0));
    taken += takenBy(airAt(riseAlong(high, slope, 0.5 * (from + to)))) * (to - from);
    from = to;
  }
  outColor = vec4(taken, 1.0);
}`, ["uPlanet"]),
  // Light that has bounced twice or more, taken as even in all directions (after S. Hillaire, 2020)
  glowing: linkProgram(FULLSCREEN_VS, `#version 300 es
precision highp float;
in vec2 vUV;
out vec4 outColor;
${AIR_GLSL}
void main() {
  vec2 at = (vUV * 32.0 - 0.5) / 31.0;
  float sunSlope = at.x * 1.4 - 0.4, high = clamp(AIR_TOP * at.y * at.y, 0.001, AIR_TOP - 0.001), r = uPlanet + high;
  vec3 sun = vec3(sqrt(max(1.0 - sunSlope * sunSlope, 0.0)), 0.0, sunSlope), once = vec3(0.0), kept = vec3(0.0);
  for (int k = 0; k < 64; k++) {
    float z = 1.0 - (2.0 * float(k) + 1.0) / 64.0, turn = float(k) * 2.39996;
    vec3 dir = vec3(sqrt(1.0 - z * z) * vec2(cos(turn), sin(turn)), z);
    float ground = wayDown(high, z), end = min(ground, wayOut(high, z)), from = 0.0;
    vec3 left = vec3(1.0);
    for (int i = 0; i < 20; i++) {
      float to = end * pow((float(i) + 1.0) / 20.0, 2.0), far = 0.5 * (from + to), h = riseAlong(high, z, far);
      vec3 here = airAt(h), taken = takenBy(here), sent = BLUE * here.x + DUST * here.y, through = exp(-taken * (to - from));
      vec3 part = left * sent * (1.0 - through) / max(taken, 1e-9);
      once += part * sunThrough(h, (r * sunSlope + far * dot(dir, sun)) / (uPlanet + h)) / (4.0 * PI);
      kept += part;
      left *= through;
      from = to;
    }
    if (ground < 1e9) {
      float slope = (r * sunSlope + end * dot(dir, sun)) / uPlanet;
      once += left * sunThrough(0.0, slope) * max(slope, 0.0) * 0.3 / PI;
    }
  }
  outColor = vec4(once / 64.0 / (1.0 - kept / 64.0), 1.0);
}`, ["uPlanet", "uThin"]),
  // Everything between the eye and what each pixel shows
  veil: frame.pass(`#version 300 es
precision highp float;
in vec2 vUV;
uniform highp sampler2D uColor;
uniform vec3 uUp, uSun; // vertical of the camera & direction of the sun
uniform float uHigh; // height of the camera (km)
uniform float uNatural;
uniform bool uSea; // water is drawn, which leaves the depth of its floor
uniform bool uCut; // a quarter of the planet is removed
uniform ivec2 uSteps; // of the sum along the line of sight: over the ground & in the sky
out vec4 outColor;
${LIGHT_GLSL}${DEPTH_GLSL}${AIR_GLSL}
// Adds up light along "dir" as far as "far": returns it, with what is left of the light behind in "left".
vec3 lightAlong(vec3 dir, float far, int most, out vec3 left) {
  left = vec3(1.0);
  float r = uPlanet + uHigh, slope = dot(dir, uUp), sunSlope = dot(uUp, uSun), towards = dot(dir, uSun), high = uHigh;
  if (high > AIR_TOP) {
    // From space, start where the line enters the air.
    float edge = uPlanet + AIR_TOP, aside = r * length(cross(dir, uUp));
    if (slope >= 0.0 || aside >= edge) return vec3(0.0);
    float half_ = sqrt((edge - aside) * (edge + aside)), start = -r * slope - half_;
    far -= start;
    if (far <= 0.0) return vec3(0.0);
    sunSlope = (r * sunSlope + start * towards) / edge;
    high = AIR_TOP;
    r = edge;
    slope = -half_ / edge;
  }
  far = min(far, wayOut(high, slope));
  // Steps get smaller towards the lowest point, where the air is thickest.
  float lowest = clamp(-r * slope, 0.0, far), turn = sqrt(lowest) / (sqrt(lowest) + sqrt(far - lowest) + 1e-9);
  int count = far > 60.0 ? most : max(most / 3, 4);
  // How much light turns by this angle: a little more forward & backward for air, mostly forward for dust
  float c2 = 1.0 + towards * towards;
  vec3 airTurn = BLUE * 0.0596831 * c2;
  float dustTurn = DUST * 0.1193662 * 0.36 * c2 / (2.64 * pow(max(1.64 - 1.6 * towards, 1e-4), 1.5));
  vec3 sum = vec3(0.0);
  float from = 0.0;
  for (int i = 0; i < count; i++) {
    float x = (float(i) + 1.0) / float(count), a = 1.0 - x / max(turn, 1e-6), b = (x - turn) / max(1.0 - turn, 1e-6);
    float to = x < turn ? lowest * (1.0 - a * a) : lowest + (far - lowest) * b * b, mid = 0.5 * (from + to);
    float h = riseAlong(high, slope, mid), sunHere = (r * sunSlope + mid * towards) / (uPlanet + h);
    vec3 here = airAt(h), taken = takenBy(here), through = exp(-taken * (to - from));
    vec3 sent = sunThrough(h, sunHere) * (airTurn * here.x + dustTurn * here.y) + glowAt(h, sunHere) * (BLUE * here.x + DUST * here.y);
    sum += left * sent * (1.0 - through) / max(taken, 1e-9);
    left *= through;
    from = to;
  }
  return sum * PI * SUN_FORCE;
}

// Stars stand in cells of a cube around the planet, one at most in each.
float starCode(vec3 p) {
  uvec3 q = uvec3(ivec3(p) + 4096);
  uint h = q.x * 0x9E3779B1u ^ q.y * 0x85EBCA6Bu ^ q.z * 0xC2B2AE35u;
  h = (h ^ (h >> 15)) * 0x2C1B3C6Du;
  h = (h ^ (h >> 12)) * 0x297A2D39u;
  return float((h ^ (h >> 15)) >> 8) / 16777216.0;
}
vec3 starsAt(vec3 dir) {
  vec3 size = abs(dir);
  float side = size.x > size.y && size.x > size.z ? 0.0 : (size.y > size.z ? 1.0 : 2.0);
  vec3 turned = side < 0.5 ? dir.yzx : (side < 1.5 ? dir.zxy : dir.xyz);
  vec2 at = turned.xy / abs(turned.z) * 90.0;
  vec3 cell = vec3(floor(at), side * 2.0 + step(0.0, turned.z));
  float lit = starCode(cell);
  // Crowded along the galaxy
  float crowd = 0.10 + 0.30 * exp(-18.0 * pow(dot(dir, vec3(0.48, 0.60, 0.64)), 2.0));
  if (lit > crowd) return vec3(0.0);
  vec2 spot = 0.2 + 0.6 * vec2(starCode(cell + 311.0), starCode(cell + 733.0));
  // As small as a pixel can show, whatever the size of the picture
  float pixel = 2.0 * uLens.y / float(textureSize(uColor, 0).y), apart = length(fract(at) - spot) / 90.0 / pixel;
  float force = 0.012 + 0.35 * pow(starCode(cell + 97.0), 14.0);
  return mix(vec3(1.0, 0.80, 0.62), vec3(0.72, 0.84, 1.0), starCode(cell + 557.0)) * force * exp(-1.4 * apart * apart);
}

void main() {
  ivec2 here = ivec2(gl_FragCoord.xy);
  vec4 c = texelFetch(uColor, here, 0);
  float depth = texelFetch(uDepth, here, 0).r, ground = min(c.a, 1.0);
  vec3 ray = rayAt(vUV), dir = normalize(ray), left;
  if (isSky(depth) && ground > 0.0) {
    // The edge of a crest: the ground is in a pixel nearby.
    ivec2 last = textureSize(uDepth, 0) - 1;
    for (int k = 0; k < 9; k++) depth = min(depth, texelFetch(uDepth, clamp(here + ivec2(k % 3, k / 3) - 1, ivec2(0), last), 0).r);
  }
  vec3 color = c.rgb;
  float slope = dot(dir, uUp), sea = wayDown(uHigh, slope), far = isSky(depth) ? sea : length(ray) * alongView(depth) * uPlanet;
  // Neither maps, whose colors have a meaning, nor the inside of the planet are seen through air.
  if (ground > 0.0 && uNatural == 1.0 && riseAlong(uHigh, slope, far) > -15.0) {
    if (uSea) far = min(far, sea);
    vec3 veil = lightAlong(dir, far, uSteps.x, left);
    color = color * left + veil * ground;
  }
  float share = ground;
  if (ground < 1.0) {
    if (uCut && sea < 1e9) {
      outColor = vec4(color, share);
      return;
    }
    vec3 sky = lightAlong(dir, sea < 1e9 && uHigh > AIR_TOP ? sea : 1e9, uSteps.y, left);
    float apart = length(dir - uSun) / 0.00465, pixel = 2.0 * uLens.y / float(textureSize(uColor, 0).y) / 0.00465;
    // Darker towards the edge. The real disk is a hundred times brighter: this one is enough to dazzle.
    float disk = (1.0 - smoothstep(1.0 - pixel, 1.0 + pixel, apart)) * (0.4 + 0.6 * sqrt(max(1.0 - apart * apart, 0.0)));
    // The trace of light that skyLight leaves at night
    sky += vec3(0.0010, 0.0014, 0.0026) * (1.0 - smoothstep(30.0, 100.0, uHigh));
    // Stars are lost in the light of day, and the page shows through empty space, never through air.
    float bright = max(sky.r, max(sky.g, sky.b));
    if (sea == 1e9) sky += (starsAt(dir) / (1.0 + 3e5 * bright * bright) + 500.0 * SUN_FORCE * disk) * left;
    bright = max(bright, max(sky.r, sky.b));
    float hides = max(min(1.0, 8.0 * sqrt(bright)), 1.0 - left.g);
    hides = mix(1.0, hides, smoothstep(30.0, 100.0, uHigh));
    color += sky * (1.0 - ground);
    share += hides * (1.0 - ground);
  }
  outColor = vec4(color, share);
}`, ["uColor", "uPlanet", "uThin", "uGlow", "uUp", "uSun", "uHigh", "uNatural", "uSea", "uCut", "uSteps"]),
};

frame.add("shadow", 0, () => {
  const planet = state.params.planet.radius_km;
  if (planet === air.planet) return;
  air.planet = planet;
  for (const [{ program, loc }, into] of [[air.thinning, air.thin], [air.glowing, air.glow]]) {
    gl.useProgram(program);
    gl.bindFramebuffer(gl.FRAMEBUFFER, into.frame);
    gl.viewport(0, 0, into.width, into.height);
    gl.disable(gl.DEPTH_TEST);
    gl.uniform1f(loc.uPlanet, planet);
    if (loc.uThin) frame.bind(10, loc.uThin, air.thin.tex);
    frame.draw();
  }
});

frame.add("post", 20, (ctx) => {
  const { cam } = ctx, { loc } = air.veil;
  frame.use(air.veil, ctx.next());
  frame.bind(10, loc.uColor, ctx.color);
  frame.bind(11, loc.uThin, air.thin.tex);
  frame.bind(12, loc.uGlow, air.glow.tex);
  gl.uniform1f(loc.uPlanet, air.planet);
  gl.uniform3f(loc.uUp, ...cam.camDir);
  gl.uniform3f(loc.uSun, ...cam.lightDir);
  gl.uniform1f(loc.uHigh, (cam.camR - 1) * air.planet);
  gl.uniform1f(loc.uNatural, ctx.natural);
  gl.uniform1i(loc.uSea, seaIsDrawn(state.view.layer, ctx.reliefExag) ? 1 : 0);
  gl.uniform1i(loc.uCut, isCut() ? 1 : 0);
  gl.uniform2i(loc.uSteps, ...[[6, 12], [9, 20], [15, 32]][QUALITY]);
  frame.draw();
});
