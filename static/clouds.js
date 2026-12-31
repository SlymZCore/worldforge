// WorldForge — clouds, fog & gases, crossed by the light of the sun. See render.js.
//
// - The weather comes from the server (/api/weather): humidity, fog of cold coasts, temperature & altitude of the
//   ground. Once per world, `bakeCover` draws the clouds of the whole planet from it, in a cube map. Closer, a
//   cube of noise carves that cover into real clouds: the ones seen from orbit are those one flies through.
// - `land` holds three maps of the relief around the camera (altitude, bottom of the valleys, top of the shadows
//   that mountains cast in the air). Fog lies in the valleys & light shafts pass between the summits thanks to them.
// - Each picture, `march` follows the rays at half resolution with a few random steps, `settle` averages them over
//   the last pictures, `lay` puts the result over the scene.
// Lengths are in km, positions are relative to the camera. Heights are those of the drawn relief: STEEP times too high.
(() => {
  const STEEP = 1.3;
  const HALVES = [9, 45, 220]; // half-width of each map of the relief (km)
  const LAND_RES = 512, FLOOR_RES = 128, SHADE_RES = 256;
  const NOISE_RES = QUALITY > 1 ? 128 : 64, COVER_RES = QUALITY > 1 ? 1024 : 512;
  // Size of a repeat of the noise that shapes each cloud, their groups, their edges, & the fog (km)
  const REPEATS = [11, 71, 2.3, 9];
  const SHARE = QUALITY > 1 ? 2 : 3; // of the width & height of the picture
  const STEPS = QUALITY > 1 ? { cloud: 44, sun: 4, fog: 26, plume: 26 } : { cloud: 26, sun: 3, fog: 14, plume: 14 };
  const MOST_PLUMES = 3;

  // ---------------- Noise ----------------
  const layered = (kind, w, h, layers, format, levels, wrap) => {
    const tex = gl.createTexture();
    gl.activeTexture(gl.TEXTURE15);
    gl.bindTexture(kind, tex);
    gl.texStorage3D(kind, levels, format, w, h, layers);
    gl.texParameteri(kind, gl.TEXTURE_MIN_FILTER, levels > 1 ? gl.LINEAR_MIPMAP_LINEAR : gl.LINEAR);
    gl.texParameteri(kind, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    for (const side of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T, gl.TEXTURE_WRAP_R]) gl.texParameteri(kind, side, wrap);
    const frames = Array.from({ length: layers }, (_, i) => {
      const made = gl.createFramebuffer();
      gl.bindFramebuffer(gl.FRAMEBUFFER, made);
      gl.framebufferTextureLayer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, tex, 0, i);
      return { frame: made, width: w, height: h };
    });
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    return { tex, frames };
  };

  // A cube that repeats without a seam: r billows of a cloud, g & b finer bubbles, a soft waves
  const bakeNoise = () => {
    const made = layered(gl.TEXTURE_3D, NOISE_RES, NOISE_RES, NOISE_RES, gl.RGBA8, Math.log2(NOISE_RES) + 1, gl.REPEAT);
    const brew = frame.pass(`#version 300 es
precision highp float;
precision highp int;
uniform float uSlice;
out vec4 outColor;
uvec3 mixed(ivec3 p, int n) { // n: cells in a repeat
  uvec3 v = uvec3((p % n + n) % n) + uvec3(n * 131, n * 17, 7);
  v = v * 1664525u + 1013904223u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  v ^= v >> 16u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  return v;
}
vec3 dice(ivec3 p, int n) { return vec3(mixed(p, n) >> 8u) / 16777215.0; }
float waves(vec3 at, int n) { // gradient noise, about -0.7 to 0.7
  vec3 p = at * float(n), f = fract(p), s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  ivec3 c = ivec3(floor(p));
  float sum = 0.0;
  for (int k = 0; k < 8; k++) {
    ivec3 o = ivec3(k & 1, (k >> 1) & 1, k >> 2);
    vec3 w = mix(1.0 - s, s, vec3(o));
    sum += w.x * w.y * w.z * dot(normalize(dice(c + o, n) - 0.5), f - vec3(o));
  }
  return sum;
}
float bubbles(vec3 at, int n) { // 1 in the middle of a cell, 0 between them
  vec3 p = at * float(n), f = fract(p);
  ivec3 c = ivec3(floor(p));
  float near = 1.0;
  for (int k = 0; k < 27; k++) {
    ivec3 o = ivec3(k % 3, (k / 3) % 3, k / 9) - 1;
    vec3 d = vec3(o) + dice(c + o, n) - f;
    near = min(near, dot(d, d));
  }
  return 1.0 - sqrt(near);
}
void main() {
  vec3 at = vec3(gl_FragCoord.xy, uSlice + 0.5) / ${NOISE_RES}.0;
  float soft = 0.0, part = 1.0;
  for (int n = 4; n <= 32; n *= 2) { soft += part * waves(at, n); part *= 0.5; }
  float large = 0.625 * bubbles(at, 5) + 0.25 * bubbles(at, 10) + 0.125 * bubbles(at, 20);
  float mid = 0.625 * bubbles(at, 10) + 0.25 * bubbles(at, 20) + 0.125 * bubbles(at, 40);
  float fine = 0.65 * bubbles(at, 20) + 0.35 * bubbles(at, 40);
  float wavy = clamp(soft * 0.75 + 0.5, 0.0, 1.0);
  outColor = vec4(large * 0.62 + wavy * 0.38, mid, fine, wavy);
}`, ["uSlice"]);
    made.frames.forEach((slice, i) => {
      frame.use(brew, slice);
      gl.uniform1f(brew.loc.uSlice, i);
      frame.draw();
      gl.deleteFramebuffer(slice.frame);
    });
    gl.deleteProgram(brew.program);
    gl.activeTexture(gl.TEXTURE15);
    gl.bindTexture(gl.TEXTURE_3D, made.tex);
    gl.generateMipmap(gl.TEXTURE_3D);
    return made.tex;
  };

  // ---------------- Weather of the planet ----------------
  const cover = { tex: null, frames: [], program: null };
  const weather = { tex: null, version: -1, ready: false, volcanoes: [] };

  async function loadWeather() {
    const version = (weather.version = state.version);
    let size = [1, 1], points = new Uint8Array([115, 0, 165, 0]), volcanoes = [];
    try {
      const res = await fetch(`/api/weather?v=${version}`);
      if (res.ok) {
        const buf = await res.arrayBuffer(), [w, h, count] = new Uint32Array(buf, 0, 3);
        size = [w, h];
        points = new Uint8Array(buf, 12, w * h * 4);
        const list = new Float32Array(buf, 12 + w * h * 4, count * 5);
        volcanoes = Array.from({ length: count }, (_, i) => ({ at: [...list.subarray(i * 5, i * 5 + 3)], crater: list[i * 5 + 3], strength: list[i * 5 + 4] }));
      }
    } catch { /* without it, the weather only follows the latitude */ }
    if (version !== state.version) return;
    if (weather.tex) gl.deleteTexture(weather.tex);
    weather.tex = gl.createTexture();
    gl.activeTexture(gl.TEXTURE15);
    gl.bindTexture(gl.TEXTURE_2D, weather.tex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, ...size, 0, gl.RGBA, gl.UNSIGNED_BYTE, points);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.activeTexture(gl.TEXTURE0);
    Object.assign(weather, { volcanoes, ready: true, baked: false });
  }

  // Clouds of the whole planet, on the faces of a cube: r how much of the sky low clouds cover, g from flat sheets (0)
  // to towers (1), b veils of ice high above, a altitude of the ground (0 to 8000 m)
  const bakeCover = (noise) => {
    if (!cover.tex) {
      cover.tex = gl.createTexture();
      gl.activeTexture(gl.TEXTURE15);
      gl.bindTexture(gl.TEXTURE_CUBE_MAP, cover.tex);
      gl.texStorage2D(gl.TEXTURE_CUBE_MAP, Math.log2(COVER_RES) + 1, gl.RGBA8, COVER_RES, COVER_RES);
      gl.texParameteri(gl.TEXTURE_CUBE_MAP, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
      cover.frames = Array.from({ length: 6 }, (_, i) => {
        const made = gl.createFramebuffer();
        gl.bindFramebuffer(gl.FRAMEBUFFER, made);
        gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_CUBE_MAP_POSITIVE_X + i, cover.tex, 0);
        return { frame: made, width: COVER_RES, height: COVER_RES };
      });
      cover.program = frame.pass(`#version 300 es
precision highp float;
precision highp sampler3D;
in vec2 vUV;
uniform sampler2D uWeather;
uniform sampler3D uNoise;
uniform int uSide;
uniform vec4 uStorms[14]; // middle, & size with the sign of the turn
out vec4 outColor;
vec3 facing(vec2 p) {
  if (uSide == 0) return vec3(1.0, -p.y, -p.x);
  if (uSide == 1) return vec3(-1.0, -p.y, p.x);
  if (uSide == 2) return vec3(p.x, 1.0, p.y);
  if (uSide == 3) return vec3(p.x, -1.0, -p.y);
  if (uSide == 4) return vec3(p.x, -p.y, 1.0);
  return vec3(-p.x, -p.y, -1.0);
}
float soft(vec3 p) { return textureLod(uNoise, p, 0.0).a - 0.5; }
float billow(vec3 p) { // about -1 to 1
  float sum = 0.0, part = 1.0;
  for (int i = 0; i < 6; i++) { sum += part * soft(p); part *= 0.66; p = p * 1.93 + 0.37; }
  return sum * 1.45;
}
void main() {
  vec3 dir = normalize(facing(vUV * 2.0 - 1.0)), p = dir;
  float lat = asin(clamp(dir.y, -1.0, 1.0)), away = abs(lat) * 57.29578;
  vec4 here = textureLod(uWeather, vec2(atan(dir.z, dir.x) / 6.2831853 + 0.5, 0.5 - lat / 3.1415927), 0.0);
  // Depressions wind the clouds around them.
  float storm = 0.0, eye = 0.0;
  for (int i = 0; i < 14; i++) {
    vec4 s = uStorms[i];
    float size = abs(s.w), d = length(dir - s.xyz) / size;
    if (d > 3.0) continue;
    float turn = sign(s.w) * 5.5 * exp(-d * 1.3), c = cos(turn), t = sin(turn);
    p = p * c + cross(s.xyz, p) * t + s.xyz * dot(s.xyz, p) * (1.0 - c);
    // Two arms, closer to each other near the middle
    vec3 e = normalize(cross(vec3(0.0, 1.0, 0.0), s.xyz)), n = cross(s.xyz, e), q = dir - s.xyz;
    float arm = cos(2.0 * (atan(dot(q, n), dot(q, e)) * sign(s.w) + 2.4 * log(d + 0.12)));
    storm += exp(-d * d * 0.8) * (0.30 + 0.75 * arm);
  }
  vec3 wavy = p + 0.10 * vec3(soft(p * 0.9), soft(p * 0.9 + 0.31), soft(p * 0.9 + 0.67));
  float wide = billow(wavy * vec3(0.55, 0.85, 0.55)), small = billow(wavy * vec3(2.3, 3.1, 2.3) + 0.5);

  float sea = 1.0 - smoothstep(0.0, 0.004, here.a);
  float rainy = exp(-pow((away - 4.0) / 8.0, 2.0)), dry = exp(-pow((away - 25.0) / 9.0, 2.0)), stormy = smoothstep(34.0, 52.0, away) * (1.0 - 0.45 * smoothstep(68.0, 85.0, away));
  float wet = mix(here.r * 1.25 - 0.05, 0.42 + 0.24 * rainy - 0.22 * dry + 0.18 * stormy, sea);
  // Snowfields are dry, but the little water of cold air is enough for clouds.
  wet += 0.30 * (1.0 - smoothstep(0.38, 0.55, here.b)) * (1.0 - wet);
  // Cells of convection: closed ones in the cold air, scattered dots elsewhere
  float cells = textureLod(uNoise, p * 5.3, 0.0).r * 0.6 + textureLod(uNoise, p * 13.7, 0.0).g * 0.4 - 0.5;
  float much = 0.75 * (wet - 0.39) + 0.60 * wide + 0.42 * small + 0.50 * cells + 0.62 * storm + 0.25 * here.g;
  float low = smoothstep(-0.06, 0.95, much);
  float tower = clamp(0.35 + 0.65 * rainy + 0.5 * (here.b - 0.62) + 0.5 * small + 0.5 * dry - 0.35 * stormy - 0.8 * here.g, 0.0, 1.0);
  float veil = billow(wavy * vec3(0.9, 5.0, 0.9) + 0.2) + 0.5 * billow(wavy * vec3(4.0, 21.0, 4.0));
  outColor = vec4(low, tower, smoothstep(0.05, 1.1, veil + 0.5 * wide + 0.4 * storm + 0.25 * rainy), here.a);
}`, ["uWeather", "uNoise", "uSide", "uStorms"]);
    }
    // Where depressions are depends on the seed of the world alone.
    let seed = 7;
    for (const c of String(state.params.seed)) seed = (seed * 31 + c.charCodeAt(0)) % 2147483647;
    const random = () => (seed = (seed * 48271 + 11) % 2147483647) / 2147483647;
    const storms = Array.from({ length: 14 }, (_, i) => {
      const south = i % 2 ? -1 : 1, lat = (south * (34 + 28 * random()) * Math.PI) / 180, lon = (Math.floor(i / 2) + 0.9 * random()) * ((2 * Math.PI) / 7);
      return [Math.cos(lat) * Math.cos(lon), Math.sin(lat), Math.cos(lat) * Math.sin(lon), south * (0.07 + 0.09 * random())];
    });
    cover.frames.forEach((side, i) => {
      const { loc } = cover.program;
      frame.use(cover.program, side);
      frame.bind(10, loc.uWeather, weather.tex);
      frame.bind(11, loc.uNoise, noise, gl.TEXTURE_3D);
      gl.uniform1i(loc.uSide, i);
      gl.uniform4fv(loc.uStorms, storms.flat());
      frame.draw();
    });
    gl.activeTexture(gl.TEXTURE15);
    gl.bindTexture(gl.TEXTURE_CUBE_MAP, cover.tex);
    gl.generateMipmap(gl.TEXTURE_CUBE_MAP);
    weather.baked = true;
  };

  // ---------------- Relief around the camera ----------------
  const land = { maps: HALVES.map(() => null), turn: 0, sun: null };
  const buildLand = () => {
    const wrap = gl.CLAMP_TO_EDGE, kind = gl.TEXTURE_2D_ARRAY, n = HALVES.length;
    land.high = layered(kind, LAND_RES, LAND_RES, n, gl.R16F, Math.log2(LAND_RES) + 1, wrap);
    land.floor = layered(kind, FLOOR_RES, FLOOR_RES, n, gl.RGBA16F, 1, wrap);
    land.shade = layered(kind, SHADE_RES, SHADE_RES, n, gl.RG16F, 1, wrap);
    // The tiles of the ground, seen from right above
    land.draw = linkProgram(`#version 300 es
precision highp float;
layout(location = 0) in vec2 aGridUV;
layout(location = 2) in vec3 aRelief;
uniform vec3 uCenter, uFromMid, uEast, uNorth; // middle of the tile, & seen from that of the map
uniform int uFace;
uniform vec2 uOrigin;
uniform float uStep, uZoom, uLift, uSea;
out float vHigh;
void main() {
  vec2 a = (aGridUV - 0.5) * uStep, mid = uOrigin + 0.5 * uStep;
  vec3 u = uFace == 0 ? vec3(0, 0, -1) : uFace == 1 ? vec3(0, 0, 1) : vec3(uFace == 5 ? -1 : 1, 0, 0);
  vec3 v = uFace == 2 ? vec3(0, 0, -1) : uFace == 3 ? vec3(0, 0, 1) : vec3(0, 1, 0);
  vec3 e = (u * a.x + v * a.y) / sqrt(1.0 + dot(mid, mid));
  float q = 2.0 * dot(uCenter, e) + dot(e, e), root = sqrt(1.0 + q);
  vec3 at = uFromMid + e - (uCenter + e) * (q / (root * (1.0 + root)));
  vHigh = max(aRelief.x * uLift, uSea);
  gl_Position = vec4(dot(at, uEast) * uZoom, dot(at, uNorth) * uZoom, 0.0, 1.0);
}`, `#version 300 es
precision highp float;
in float vHigh;
out vec4 outColor;
void main() { outColor = vec4(vHigh, 0.0, 0.0, 1.0); }`, ["uCenter", "uFromMid", "uEast", "uNorth", "uFace", "uOrigin", "uStep", "uZoom", "uLift", "uSea"]);
    // r bottom of the valleys around, g mean altitude, b how foggy the place is
    land.sink = frame.pass(`#version 300 es
precision highp float;
precision highp sampler2DArray;
in vec2 vUV;
uniform sampler2DArray uHigh;
uniform sampler2D uWeather;
uniform float uLayer, uHalf, uRadius;
uniform vec3 uMid, uEast, uNorth;
out vec4 outColor;
void main() {
  float reach = max(0.7, 2.2 * uHalf / ${LAND_RES}.0), level = log2(max(reach * ${LAND_RES}.0 / (2.0 * uHalf), 1.0));
  float here = textureLod(uHigh, vec3(vUV, uLayer), level).r, low = 0.0, mean = 0.0, sum = 0.0;
  for (int y = -6; y <= 6; y++) for (int x = -6; x <= 6; x++) {
    vec2 o = vec2(x, y);
    float w = exp(-dot(o, o) / 14.0), h = textureLod(uHigh, vec3(vUV + o * reach / (2.0 * uHalf), uLayer), level).r;
    low += w * exp((here - h) / 0.12);
    mean += w * h;
    sum += w;
  }
  vec3 dir = normalize(uMid + (uEast * (vUV.x * 2.0 - 1.0) + uNorth * (vUV.y * 2.0 - 1.0)) * uHalf / uRadius);
  vec4 wet = textureLod(uWeather, vec2(atan(dir.z, dir.x) / 6.2831853 + 0.5, 0.5 - asin(clamp(dir.y, -1.0, 1.0)) / 3.1415927), 0.0);
  float sea = 1.0 - smoothstep(0.0, 0.004, wet.a);
  float foggy = max(max(mix(smoothstep(0.22, 0.75, wet.r), 0.30, sea), wet.g), 0.45 * (1.0 - smoothstep(0.38, 0.52, wet.b)));
  outColor = vec4(here - 0.12 * log(low / sum), mean / sum, foggy, 1.0);
}`, ["uHigh", "uWeather", "uLayer", "uHalf", "uRadius", "uMid", "uEast", "uNorth"]);
    // r height under which the relief hides the sun, g half-width of the edge of that shadow
    land.cast = frame.pass(`#version 300 es
precision highp float;
precision highp sampler2DArray;
in vec2 vUV;
uniform sampler2DArray uHigh;
uniform float uLayer, uHalf, uRadius, uNext; // half-width of the next map, 0 if there is none
uniform vec3 uSunAt; // direction of the sun on the map & its slope
uniform vec4 uToNext; // from this map to the next one: offset, scale
out vec4 outColor;
void main() {
  float cell = 2.0 * uHalf / ${LAND_RES}.0, far = min(9.0 / uSunAt.z, 260.0), grow = pow(far / cell, 1.0 / 59.0);
  float s = 1.5 * cell, top = -9.0, wide = 0.0;
  for (int i = 0; i < 60 && s < far; i++) {
    vec2 at = vUV + uSunAt.xy * s / (2.0 * uHalf), off = abs(at - 0.5);
    float level = log2(max(s * (grow - 1.0) / cell, 1.0)), h;
    if (max(off.x, off.y) < 0.49) h = textureLod(uHigh, vec3(at, uLayer), level).r;
    else {
      if (uNext <= 0.0) break;
      h = textureLod(uHigh, vec3((at - 0.5) * uToNext.z + 0.5 + uToNext.xy, uLayer + 1.0), max(level + log2(uToNext.z), 0.0)).r;
    }
    h -= s * uSunAt.z + s * s / (2.0 * uRadius);
    if (h > top) { top = h; wide = s; }
    s *= grow;
  }
  outColor = vec4(top, 0.03 + 0.010 * wide, 0.0, 1.0);
}`, ["uHigh", "uLayer", "uHalf", "uRadius", "uNext", "uSunAt", "uToNext"]);
  };

  // The tiles at hand that cover a map, coarse ones first
  const tilesOf = (mid, east, north, half) => {
    const found = new Map(), { version, layer } = state.view, side = 14;
    const most = Math.max(0, Math.min(MAX_LOD_LEVEL, Math.floor(Math.log2((1.6 * 3) / half))));
    for (let j = 0; j < side; j++) {
      for (let i = 0; i < side; i++) {
        const [a, b] = [i, j].map((k) => ((2 * k) / (side - 1) - 1) * half);
        const { face, u, v } = sphereToCube(v3Norm([0, 1, 2].map((k) => mid[k] + east[k] * a + north[k] * b)));
        for (let level = most; level >= 0; level--) {
          const n = 1 << level, [x, y] = [u, v].map((c) => Math.max(0, Math.min(n - 1, Math.floor((c + 1) * 0.5 * n))));
          const key = tileKey(version, layer, face, level, x, y), entry = state.tileCache.get(key);
          if (entry?.state !== "ready") continue;
          found.set(key, { entry, face, level, x, y });
          break;
        }
      }
    }
    return [...found.values()].sort((p, q) => p.level - q.level);
  };

  const drawMap = (k, mid, tiles, reliefExag, radius) => {
    const half = HALVES[k] / radius, east = v3Norm(v3Cross([0, 1, 0], mid)), north = v3Cross(mid, east), { program, loc } = land.draw;
    gl.useProgram(program);
    gl.bindFramebuffer(gl.FRAMEBUFFER, land.high.frames[k].frame);
    gl.viewport(0, 0, LAND_RES, LAND_RES);
    gl.disable(gl.DEPTH_TEST);
    gl.bindVertexArray(patchGrid.vao);
    gl.uniform3f(loc.uEast, ...east);
    gl.uniform3f(loc.uNorth, ...north);
    gl.uniform1f(loc.uZoom, 1 / half);
    gl.uniform1f(loc.uLift, reliefExag * radius);
    gl.uniform1f(loc.uSea, state.showWater ? 0 : -20);
    for (const { entry, face, level, x, y } of tiles) {
      const step = 2 / (1 << level), u = x * step - 1, v = y * step - 1, center = cubeToSphere(face, u + 0.5 * step, v + 0.5 * step);
      gl.uniform1i(loc.uFace, face);
      gl.uniform2f(loc.uOrigin, u, v);
      gl.uniform1f(loc.uStep, step);
      gl.uniform3f(loc.uCenter, ...center);
      gl.uniform3f(loc.uFromMid, ...v3Sub(center, mid));
      gl.bindBuffer(gl.ARRAY_BUFFER, entry.heightBuf);
      gl.enableVertexAttribArray(2);
      gl.vertexAttribPointer(2, 3, gl.FLOAT, false, 16, 0);
      gl.drawElements(gl.TRIANGLES, patchGrid.surfaceIndexCount, gl.UNSIGNED_SHORT, 0);
    }
    gl.enable(gl.DEPTH_TEST);
    gl.activeTexture(gl.TEXTURE15);
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, land.high.tex);
    gl.generateMipmap(gl.TEXTURE_2D_ARRAY);

    frame.use(land.sink, land.floor.frames[k]);
    const at = land.sink.loc;
    frame.bind(10, at.uHigh, land.high.tex, gl.TEXTURE_2D_ARRAY);
    frame.bind(11, at.uWeather, weather.tex);
    gl.uniform1f(at.uLayer, k);
    gl.uniform1f(at.uHalf, HALVES[k]);
    gl.uniform1f(at.uRadius, radius);
    gl.uniform3f(at.uMid, ...mid);
    gl.uniform3f(at.uEast, ...east);
    gl.uniform3f(at.uNorth, ...north);
    frame.draw();
    return { mid, east, north };
  };

  const castShadows = (k, sun, radius) => {
    const map = land.maps[k], next = land.maps[k + 1], { loc } = land.cast;
    const flat = [v3Dot(sun, map.east), v3Dot(sun, map.north)], run = Math.max(1e-4, Math.hypot(...flat));
    frame.use(land.cast, land.shade.frames[k]);
    frame.bind(10, loc.uHigh, land.high.tex, gl.TEXTURE_2D_ARRAY);
    gl.uniform1f(loc.uLayer, k);
    gl.uniform1f(loc.uHalf, HALVES[k]);
    gl.uniform1f(loc.uRadius, radius);
    gl.uniform1f(loc.uNext, next ? HALVES[k + 1] : 0);
    gl.uniform3f(loc.uSunAt, flat[0] / run, flat[1] / run, Math.max(0.02, v3Dot(sun, map.mid) / run));
    if (next) {
      const shift = v3Sub(map.mid, next.mid), scale = radius / (2 * HALVES[k + 1]);
      gl.uniform4f(loc.uToNext, v3Dot(shift, next.east) * scale, v3Dot(shift, next.north) * scale, HALVES[k] / HALVES[k + 1], 0);
    }
    frame.draw();
  };

  // Redraws a map when the camera leaves its middle, better tiles come or the sun moves: one at a time, unless the
  // view just jumped elsewhere.
  const followLand = ({ cam, reliefExag }, radius) => {
    const high = (cam.camR - 1) * radius;
    const sunMoved = !land.sun || v3Dot(land.sun, cam.lightDir) < 0.99999;
    const world = `${state.view.version}:${state.view.layer}:${reliefExag}:${state.showWater}`;
    const jobs = [];
    for (let k = HALVES.length - 1; k >= 0; k--) {
      const old = land.maps[k], reach = Math.min(0.5 * HALVES[k], 3 * high) / radius;
      const mid = v3Norm(v3Add(cam.camDir, v3Scale(cam.hNorth, reach)));
      const lost = !old || old.world !== world || Math.hypot(...v3Sub(old.mid, mid)) * radius > 0.6 * HALVES[k];
      const left = lost || Math.hypot(...v3Sub(old.mid, mid)) * radius > 0.2 * HALVES[k];
      jobs.push({ k, mid: left ? mid : old.mid, lost, left });
    }
    const jumped = jobs.some((job) => job.lost);
    land.turn = (land.turn + 1) % 12;
    for (const { k, mid, left } of jobs) {
      const old = land.maps[k];
      if (!jumped && !left && land.turn !== k * 4) {
        if (sunMoved) castShadows(k, cam.lightDir, radius);
        continue;
      }
      const east = v3Norm(v3Cross([0, 1, 0], mid)), tiles = tilesOf(mid, east, v3Cross(mid, east), HALVES[k] / radius);
      const seen = tiles.map((t) => `${t.face},${t.level},${t.x},${t.y}`).join();
      if (jumped || left || seen !== old.seen) {
        land.maps[k] = { ...drawMap(k, mid, tiles, reliefExag, radius), seen, world };
        castShadows(k, cam.lightDir, radius);
      } else if (sunMoved) castShadows(k, cam.lightDir, radius);
    }
    if (sunMoved) land.sun = [...cam.lightDir];
  };

  // ---------------- Along the rays ----------------
  const LAST = HALVES.length - 1;
  const AIR = `
const float PI = 3.14159265;
uniform float uRadius, uHigh; // of the planet, & height of the camera (km)
uniform vec3 uUp, uSun;
float heightOf(vec3 p) {
  float r = uRadius + uHigh, q = 2.0 * r * dot(uUp, p) + dot(p, p);
  return uHigh + q / (r + sqrt(max(r * r + q, 0.0)));
}
uniform float uDay; // lowest sun: without the axis, the whole planet is in the light
// Vertical of a place, as far as light is concerned
vec3 facingSun(vec3 up, float h) {
  float is = dot(up, uSun), high = clamp(is + sqrt(2.0 * max(h, 0.0) / uRadius), uDay, 1.0); // up there, the sun sets later
  return uSun * high + normalize(up - uSun * is + 1e-6) * sqrt(1.0 - high * high);
}
// Way to the scene. Water leaves the depth of its floor: "uSea" tells to stop at its surface.
uniform bool uSea;
float sceneAt(float d, vec3 ray) {
  float far = isSky(d) ? 60000.0 : alongView(d) * length(ray) * uRadius, b = (uRadius + uHigh) * dot(uUp, normalize(ray)), c = max(uHigh, 0.0) * (2.0 * uRadius + uHigh), q = b * b - c;
  return uSea && b < 0.0 && q > 0.0 ? min(far, c / (sqrt(q) - b)) : far;
}
vec3 upAt(vec3 p) { return normalize(uUp * (uRadius + uHigh) + p); }
float forward(float along, float g) { return (1.0 - g * g) / (4.0 * PI * pow(1.0 + g * g - 2.0 * g * along, 1.5)); }
`;
  let march = null, settle = null, lay = null;
  const buildPasses = () => {
    march = frame.pass(`#version 300 es
precision highp float;
precision highp sampler3D;
precision highp sampler2DArray;
precision highp samplerCube;
in vec2 vUV;
${DEPTH_GLSL}
${LIGHT_GLSL}
${AIR}
uniform sampler3D uNoise;
uniform samplerCube uCover;
uniform sampler2DArray uFloor, uShade;
uniform vec4 uMap[${LAST + 1}]; // camera on the map (km), half-width
uniform vec3 uMapEast[${LAST + 1}], uMapNorth[${LAST + 1}];
uniform vec3 uAnchor[${REPEATS.length}]; // where the camera is in each noise
uniform vec2 uDrift; // cosine & sine of the turn that the wind has given to the clouds
uniform float uCrowd; // clouds leave room for the landscape when it is seen from close
uniform float uTurn, uTime, uClouds, uFog, uPixel;
uniform int uPlumes;
uniform vec4 uVent[${MOST_PLUMES}]; // crater, seen from the camera, & its radius
uniform vec4 uWind[${MOST_PLUMES}]; // where the wind blows, & strength of the plume
layout(location = 0) out vec4 outLight; // light sent to the eye, share of the scene that shows through
layout(location = 1) out vec4 outPlace; // distances of the scene & of the clouds, light left on the ground

vec4 noiseAt(vec3 p, int k, float level) {
  float repeat = k == 0 ? ${REPEATS[0].toFixed(1)} : k == 1 ? ${REPEATS[1].toFixed(1)} : k == 2 ? ${REPEATS[2].toFixed(1)} : ${REPEATS[3].toFixed(1)};
  p.xz = vec2(uDrift.x * p.x - uDrift.y * p.z, uDrift.y * p.x + uDrift.x * p.z);
  float pixel = level + log2(${NOISE_RES}.0 / repeat);
  return textureLod(uNoise, p / repeat + uAnchor[k], pixel);
}

// ---- Clouds ----
vec4 coverAt(vec3 p, float t) { return textureLod(uCover, upAt(p), log2(max(t * uPixel * ${COVER_RES}.0 / (1.6 * uRadius), 1.0))); }
// Bottom & top of the clouds there
vec2 layerOf(vec4 cover) {
  float bottom = 8.0 * cover.a + mix(0.45, 1.15, cover.g);
  return ${STEEP.toFixed(1)} * vec2(bottom, bottom + mix(0.55, 2.3, cover.g * smoothstep(0.1, 0.8, cover.r)));
}
// How dense a cloud is there; "size" is that of what can be seen (km, log2)
float cloudAt(vec3 p, float h, vec4 cover, float size, bool whole) {
  vec2 layer = layerOf(cover);
  float x = (h - layer.x) / (layer.y - layer.x);
  if (x <= 0.0 || x >= 1.0 || cover.r < 0.02) return 0.0;
  float group = noiseAt(p, 1, size).a - 0.5;
  float much = clamp(cover.r * uCrowd + 1.3 * group * min(1.0, 3.0 * cover.r), 0.0, 1.0);
  if (much <= 0.0) return 0.0;
  float blur = smoothstep(-2.8, -0.4, size);
  vec4 n = noiseAt(p, 0, size);
  // Flat bottoms, rounded tops
  float round = 0.30 * (1.0 - smoothstep(0.0, 0.10, x)) + mix(0.18, 0.30, cover.g) * smoothstep(mix(0.45, 0.15, cover.g), 1.0, x) + 0.25 * smoothstep(0.75, 1.0, x);
  float d = n.r - round - mix(0.62, 0.32, much);
  // From afar a pixel holds many clouds, which melt into one another.
  float soft = 0.30 * much * much * clamp(1.0 + 5.0 * (n.r - 0.48), 0.0, 2.0) * smoothstep(0.0, 0.2, x) * (1.0 - smoothstep(0.5, 1.0, x));
  if (d <= 0.0 && blur <= 0.0) return 0.0;
  if (whole && blur < 1.0) {
    vec4 f = noiseAt(p, 2, size);
    // Billows at the top, wisps at the bottom
    float torn = 0.34 * (0.62 - n.g) + 0.24 * (mix(1.0 - f.g, f.g, smoothstep(0.1, 0.4, x)) * -1.0 + 0.62) + 0.10 * (0.6 - f.b);
    d -= max(torn, -0.02) * (1.0 - smoothstep(0.05, 0.40, d));
  }
  return mix(clamp(d * 5.0, 0.0, 1.0), soft, blur);
}
const float THICK = 16.0; // of the densest cloud (1/km)

// Distances between which the ray is less than "h" high, for a camera above (x < 0: never)
vec2 crossing(float b, float h) {
  float c = (uHigh - h) * (2.0 * uRadius + uHigh + h), q = b * b - c;
  if (q <= 0.0) return vec2(-1.0);
  float root = sqrt(q), far = b < 0.0 ? root - b : -c / (b + root);
  return vec2(b < 0.0 ? c / (root - b) : -b - root, far);
}

vec4 clouds(vec3 dir, float scene, float dice, inout float place) {
  const float LOW = 0.4, TOP = 12.0;
  float b = (uRadius + uHigh) * dot(uUp, dir), from = 0.0, to;
  vec2 top = crossing(b, TOP), low = crossing(b, LOW);
  if (uHigh > TOP) { if (top.x < 0.0) return vec4(0.0, 0.0, 0.0, 1.0); from = top.x; }
  to = low.x > 0.0 ? low.x : top.y;
  if (uHigh < LOW) from = low.y;
  to = min(min(to, scene), from + 900.0);
  if (to <= from) return vec4(0.0, 0.0, 0.0, 1.0);
  // Steep rays only have to cross the layer of the place.
  if (to - from < 700.0) {
    vec2 layer = vec2(1e3, -1e3);
    for (int k = 0; k < 5; k++) {
      float t = mix(from, to, float(k) * 0.25);
      vec2 here = layerOf(coverAt(dir * t, t));
      layer = vec2(min(layer.x, here.x), max(layer.y, here.y));
    }
    layer += vec2(-0.4, 0.9);
    vec2 a = crossing(b, layer.y), z = crossing(b, layer.x);
    if (uHigh > layer.y) { if (a.x < 0.0) return vec4(0.0, 0.0, 0.0, 1.0); from = max(from, a.x); }
    if (uHigh > layer.x) { if (z.x > 0.0) to = min(to, z.x); } else from = max(from, z.y);
    if (uHigh < layer.y) to = min(to, a.y);
    if (to <= from) return vec4(0.0, 0.0, 0.0, 1.0);
  }

  float along = dot(dir, uSun), left = 1.0, weight = 0.0, sum = 0.0, start = from + 1.5, grow = log(1.0 + (to - from) / start);
  float ahead = 0.55 * forward(along, 0.80) + 0.45 * forward(along, -0.15), wide = forward(along, 0.45), even = forward(along, 0.1);
  vec3 light = vec3(0.0), sky = light;
  float before = 0.0;
  for (int i = 0; i < ${STEPS.cloud}; i++) {
    float here = start * (exp(grow * (float(i) + dice) / ${STEPS.cloud}.0) - 1.0), next = start * (exp(grow * float(i + 1) / ${STEPS.cloud}.0) - 1.0);
    float run = next - before, t = from + here;
    before = next;
    vec3 p = dir * t;
    float h = heightOf(p);
    vec4 cover = coverAt(p, t);
    float size = log2(max(max(t * uPixel, 0.05 * run), 0.01)), d = cloudAt(p, h, cover, size, true) * mix(0.02, 1.0, smoothstep(0.5, 11.0, t)); // the view is never lost in a cloud
    if (d <= 0.0) continue;
    vec3 day = facingSun(upAt(p), h);
    if (sum <= 0.0) sky = skyLight(day, day, uSun);
    float depth = 0.0, s = 0.10, reach = 0.0;
    for (int k = 0; k < ${STEPS.sun}; k++) {
      vec3 q = p + uSun * (reach + 0.5 * s);
      depth += s * cloudAt(q, heightOf(q), cover, size, false);
      if (depth > 0.6) break; // dark enough already
      reach += s;
      s *= 2.1;
    }
    depth *= THICK;
    // Light bounces many times inside a cloud: each bounce goes deeper & forgets where it came from.
    float lit = ahead * exp(-depth) + 1.4 * wide * exp(-0.35 * depth) + 2.3 * even * exp(-0.16 * depth);
    vec2 layer = layerOf(cover);
    float x = clamp((h - layer.x) / (layer.y - layer.x), 0.0, 1.0);
    lit *= mix(1.0, 1.0 - exp(-(4.0 * d + 0.5 * depth) * 1.5), 0.55 * (0.5 - 0.5 * along));
    vec3 color = sunLight(day, uSun) * PI * lit + sky * mix(0.60, 1.30, x) + sunLight(day, uSun) * 0.10 * (1.0 - x) * max(dot(day, uSun), 0.0);
    float gone = left * (1.0 - exp(-d * THICK * run));
    light += gone * color;
    weight += gone * t;
    sum += gone;
    left -= gone;
    if (left < 0.01) { light /= 1.0 - left; left = 0.0; break; }
  }
  if (sum > 0.0) place = weight / sum;
  // Far clouds melt in the air in front of them, which is already in the picture.
  vec3 at = dir * place;
  float a = exp(-max(uHigh, 0.0) / 8.0), z = exp(-max(heightOf(at), 0.0) / 8.0), slope = abs(dot(upAt(at), dir));
  float seen = exp(-min(place * max(a, z), 8.0 * abs(a - z) / max(slope, 0.012) + place * min(a, z)) / 150.0);
  return vec4(light * seen, 1.0 - (1.0 - left) * seen);
}

// Veils of ice, thin enough to be a surface
vec4 veils(vec3 dir, float scene, out float t) {
  const float H = 12.5;
  vec2 cut = crossing((uRadius + uHigh) * dot(uUp, dir), H);
  t = uHigh > H ? cut.x : cut.y;
  if (t <= 0.0 || t > scene) return vec4(0.0, 0.0, 0.0, 1.0);
  vec3 p = dir * t, up = upAt(p), day = facingSun(up, H);
  float much = coverAt(p, t).b;
  if (much < 0.01) return vec4(0.0, 0.0, 0.0, 1.0);
  float size = log2(max(t * uPixel, 0.01));
  vec3 q = p; q.y *= 3.0;
  float n = noiseAt(q, 1, size).a * 0.65 + noiseAt(q, 0, size).a * 0.35;
  float d = much * smoothstep(0.62 - 0.55 * much, 1.0 - 0.3 * much, n) * 0.55;
  float cover = 1.0 - exp(-d / max(abs(dot(dir, up)), 0.12));
  float along = dot(dir, uSun);
  vec3 color = sunLight(day, uSun) * PI * (0.5 * forward(along, 0.7) + 0.5 * forward(along, 0.0) + 0.09) + skyLight(day, day, uSun) * 0.8;
  cover *= exp(-t * exp(-max(uHigh, 0.0) / 12.0) / 260.0);
  // From space, those at the edge of the planet are lost in the air.
  cover *= mix(1.0, smoothstep(0.02, 0.15, abs(dot(dir, up))), smoothstep(15.0, 60.0, uHigh));
  return vec4(color * cover, 1.0 - cover);
}

// Share of the sun that clouds let through to a place under them
float underClouds(vec3 p, float h, float t) {
  vec4 cover = coverAt(p, t);
  vec2 layer = layerOf(cover);
  float mid = mix(layer.x, layer.y, 0.3), sunny = dot(upAt(p), uSun), high = max(sunny, 0.08);
  if (h > mid || cover.r < 0.02) return 1.0;
  vec3 q = p + uSun * ((mid - h) / high);
  float size = max(log2(max(t * uPixel, 0.01)), -3.0);
  return mix(1.0, exp(-5.0 * cloudAt(q, heightOf(q), coverAt(q, t), size, false)), smoothstep(0.0, 0.1, sunny));
}

// ---- Fog & light shafts ----
// Bottom of the valleys, mean altitude, fogginess; top of the shadow of the relief & softness of its edge
void landAt(vec3 p, float h, out vec3 low, out vec2 shade) {
  float shrink = 1.0 / (1.0 + h / uRadius);
  low = vec3(0.0, 0.0, 0.3);
  shade = vec2(-9.0, 1.0);
  for (int k = 0; k <= ${LAST}; k++) {
    vec2 at = (vec2(dot(p, uMapEast[k]), dot(p, uMapNorth[k])) + uMap[k].xy) * shrink / uMap[k].z;
    float edge = max(abs(at.x), abs(at.y));
    if (edge > 0.96) continue;
    vec3 uv = vec3(at * 0.5 + 0.5, float(k));
    low = textureLod(uFloor, uv, 0.0).rgb;
    shade = textureLod(uShade, uv, 0.0).rg;
    return;
  }
}
vec4 fog(vec3 dir, float scene, float dice) {
  float b = (uRadius + uHigh) * dot(uUp, dir), from = 0.0, to = min(scene, 240.0 + uHigh);
  const float TOP = 9.0;
  if (uHigh > TOP) {
    vec2 top = crossing(b, TOP);
    if (top.x < 0.0) return vec4(0.0, 0.0, 0.0, 1.0);
    from = top.x;
  } else if (b > 0.0) to = min(to, crossing(b, TOP).y);
  if (to <= from) return vec4(0.0, 0.0, 0.0, 1.0);
  // Seen from above, fog only lies at the end of the ray.
  float slope = scene < 50000.0 ? -dot(dir, upAt(dir * scene)) : 0.0;
  if (uHigh > 1.0 && slope > 0.02) from = max(from, to - 1.6 / slope);
  float along = dot(dir, uSun), left = 1.0, before = 0.0, start = 0.4 + 0.3 * from, grow = log(1.0 + (to - from) / start);
  float sunny = dot(uUp, uSun), dawn = 1.0 - smoothstep(0.08, 0.55, sunny);
  float haze = 0.35 * forward(along, 0.76) + 0.15 * forward(along, 0.2), mist = 0.45 * forward(along, 0.65) + 0.55 * forward(along, 0.0) + 0.10;
  vec3 light = vec3(0.0), day = facingSun(upAt(dir * from), 0.0), sky = skyLight(day, day, uSun);
  for (int i = 0; i < ${STEPS.fog}; i++) {
    float here = start * (exp(grow * (float(i) + dice) / ${STEPS.fog}.0) - 1.0), next = start * (exp(grow * float(i + 1) / ${STEPS.fog}.0) - 1.0);
    float run = next - before, t = from + here;
    before = next;
    vec3 p = dir * t, low;
    float h = heightOf(p);
    vec2 shade;
    landAt(p, h, low, shade);
    // Cold air flows down & fills the valleys, more so where they are deep.
    float deep = clamp(0.65 * (low.g - low.r), 0.06, 0.55), size = log2(max(t * uPixel, 0.01));
    float n = noiseAt(p, 3, size).a, patchy = noiseAt(p, 1, size).a;
    float level = low.r + deep * (0.35 + 1.3 * n);
    float much = smoothstep(0.60, 0.88, patchy + 0.30 * low.b * (0.7 + 0.6 * dawn));
    float lying = much * (1.0 - smoothstep(level - 0.75 * deep, level + 0.35 * deep, h)) * (0.4 + 3.2 * n * n) * mix(0.8, 1.7, dawn) * mix(0.15, 1.0, smoothstep(0.1, 5.0, t));
    float thin = 0.0028 * (1.0 + 1.6 * dawn) * exp(-max(h - low.r, 0.0) / 1.6);
    float open = smoothstep(shade.x - shade.y, shade.x + shade.y, h);
    ${QUALITY > 1 ? "if (i % 3 == 0 && open > 0.0 && t > 1.0 && left > 0.1) open *= underClouds(p, h, t);" : ""}
    vec3 sun = sunLight(facingSun(upAt(p), h), uSun) * PI * open;
    float full = lying + thin, gone = left * (1.0 - exp(-full * run));
    light += gone * (lying * (sun * mist + sky * 1.7) + thin * (sun * haze + sky * 0.35)) / full;
    left -= gone;
  }
  float seen = 1.0 - smoothstep(60.0, 260.0, uHigh);
  return vec4(light * seen, mix(1.0, left, seen));
}

// ---- Gases of volcanoes ----
vec4 plume(int k, vec3 dir, float scene, float dice, out float place) {
  vec3 vent = uVent[k].xyz, wind = uWind[k].xyz, up = normalize(uUp * (uRadius + uHigh) + vent), side = cross(up, wind);
  float strong = uWind[k].w, ash = smoothstep(0.35, 0.75, strong), wide = min(uVent[k].w, 0.35);
  float high = ${STEEP.toFixed(1)} * mix(0.5, 5.0, strong), far = mix(4.0, 42.0, strong);
  place = 0.0;
  vec3 day = facingSun(up, high);
  // Box around the plume, along the wind, across & upwards
  vec3 o = -vec3(dot(vent, wind), dot(vent, side), dot(vent, up)), d = vec3(dot(dir, wind), dot(dir, side), dot(dir, up));
  vec3 lo = vec3(-0.45 * high, -0.30 * far, -0.2), hi = vec3(far, 0.30 * far, 1.5 * high);
  vec3 a = (lo - o) / d, z = (hi - o) / d, first = min(a, z), last = max(a, z);
  float from = max(max(first.x, max(first.y, first.z)), 0.0), to = min(min(last.x, min(last.y, last.z)), scene);
  if (to <= from) return vec4(0.0, 0.0, 0.0, 1.0);
  float along = dot(dir, uSun), left = 1.0, weight = 0.0, step = (to - from) / ${STEPS.plume}.0;
  vec3 light = vec3(0.0), sun = sunLight(day, uSun) * PI, sky = skyLight(day, day, uSun);
  vec3 matter = mix(vec3(0.95), vec3(0.27, 0.265, 0.26), ash);
  for (int i = 0; i < ${STEPS.plume}; i++) {
    float t = from + (float(i) + dice) * step;
    vec3 q = o + d * t;
    vec2 dense = vec2(0.0);
    vec3 bend = (textureLod(uNoise, q * vec3(0.05, 0.07, 0.07) - vec3(0.0006 * uTime, 0.0, 0.0), 2.0).arg - 0.48) * 0.9 * (0.15 * max(q.z, 0.0) + 0.05 * max(q.x, 0.0));
    // The second look, towards the sun, tells how much light is left.
    for (int j = 0; j < 2; j++) {
      vec3 w = q + bend + float(j) * 0.35 * vec3(dot(uSun, wind), dot(uSun, side), dot(uSun, up)) * (0.3 + 0.05 * high + 0.03 * max(q.x, 0.0));
      float s = max(w.x, 0.0), rise = high * sqrt(s / (s + 0.45 * high)), up1 = clamp(w.z / high, 0.0, 0.97);
      float span = wide + 0.17 * min(max(w.z, 0.0), high) + 0.075 * s;
      // Distance to the middle of the plume, which rises straight before the wind bends it
      float ahead = w.x - 0.45 * high * up1 * up1 / (1.0 - up1 * up1), above = w.z - rise;
      float off = length(vec2(w.y, w.x > 0.0 ? ahead * above / max(length(vec2(ahead, above)), 1e-4) : ahead)) / span;
      if (off >= 1.0 || w.z < -0.1) continue;
      // The gases swirl as they are carried away, in ever larger billows.
      vec3 carried = (w - vec3(0.012, 0.0, 0.006) * uTime) / (1.0 + 0.7 * high);
      vec4 n = mix(textureLod(uNoise, carried, 0.0), textureLod(uNoise, carried * 0.31, 0.0), smoothstep(0.2, 1.6, span));
      float body = clamp((1.0 - off * off) * 1.9 - 3.6 * (0.62 - n.r) - 1.0 * (0.5 - n.g) - 0.55, 0.0, 1.0);
      dense[j] = body * exp(-2.6 * s / far) * mix(2.2, 6.0, ash) * min(1.0, 0.5 / span + 0.15);
    }
    if (dense.x <= 0.0) continue;
    float shade = exp(-dense.y * (0.5 + 0.08 * high));
    float lit = (0.6 * forward(along, 0.6) + 0.4 * forward(along, -0.1)) * shade + 0.17 * exp(-0.35 * dense.y);
    float gone = left * (1.0 - exp(-dense.x * step));
    light += gone * matter * (sun * lit + sky * 0.9);
    weight += gone * t;
    left -= gone;
  }
  if (left < 1.0) place = weight / (1.0 - left);
  return vec4(light, left);
}

vec4 over(vec4 near, vec4 far) { return vec4(near.rgb + near.a * far.rgb, near.a * far.a); }

void main() {
  vec2 uv = vUV;
  float d = textureLod(uDepth, uv, 0.0).r;
  vec3 ray = rayAt(uv);
  float scene = sceneAt(d, ray);
  vec3 dir = normalize(ray);
  // Random starts, different at each picture
  float dice = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))) + uTurn * 0.61803399);
  float place = 60000.0, away = place;
  vec4 all = vec4(0.0, 0.0, 0.0, 1.0);
  float lit = 1.0;
  if (uClouds > 0.0) {
    all = clouds(dir, scene, dice, place);
    vec4 high = veils(dir, scene, away);
    if (place >= 60000.0 && high.a < 1.0) place = away;
    all = uHigh > 12.5 ? over(high, all) : over(all, high);
    if (scene < 50000.0) lit = underClouds(dir * scene, heightOf(dir * scene), scene);
  }
  if (uFog > 0.0) {
    // What lies nearer than the clouds goes over them.
    vec4 low = fog(dir, scene, dice);
    all = uHigh > 3.0 ? over(all, low) : over(low, all);
    for (int k = 0; k < uPlumes; k++) {
      float t;
      vec4 gas = plume(k, dir, scene, dice, t);
      if (gas.a >= 1.0) continue;
      all = t < place ? over(gas, all) : over(all, gas);
      if (all.a < 0.6) place = min(place, t);
    }
  }
  outLight = all;
  outPlace = vec4(min(scene, 60000.0), min(place, 60000.0), lit, 1.0);
}`, ["uRadius", "uHigh", "uUp", "uSun", "uDay", "uSea", "uNoise", "uCover", "uFloor", "uShade", "uMap", "uMapEast", "uMapNorth", "uAnchor", "uDrift", "uCrowd", "uTurn", "uTime", "uClouds", "uFog", "uPixel", "uPlumes", "uVent", "uWind"]);

    // Mixes the new picture with the last ones, moved to where they are now seen
    settle = frame.pass(`#version 300 es
precision highp float;
in vec2 vUV;
${DEPTH_GLSL}
uniform sampler2D uLight, uPlace, uOldLight, uOldPlace;
uniform vec3 uMoved; // of the camera since the last picture (km)
uniform vec3 uOldRight, uOldTop, uOldForward;
uniform float uKeep;
layout(location = 0) out vec4 outLight;
layout(location = 1) out vec4 outPlace;
void main() {
  ivec2 at = ivec2(gl_FragCoord.xy), most = textureSize(uLight, 0) - 1;
  vec4 light = texelFetch(uLight, at, 0), place = texelFetch(uPlace, at, 0), sum = light, square = light * light;
  for (int k = 0; k < 8; k++) {
    int j = k < 4 ? k : k + 1;
    vec4 c = texelFetch(uLight, clamp(at + ivec2(j % 3, j / 3) - 1, ivec2(0), most), 0);
    sum += c;
    square += c * c;
  }
  vec3 dir = normalize(rayAt(vUV));
  float t = mix(min(place.r, 400.0), min(place.r, place.g), smoothstep(0.0, 0.4, 1.0 - light.a));
  vec3 p = dir * t + uMoved;
  vec3 q = vec3(dot(p, uOldRight), dot(p, uOldTop), dot(p, uOldForward));
  vec2 uv = q.xy / max(q.z, 1e-6) / uLens.xy * 0.5 + 0.5;
  outLight = light;
  outPlace = place;
  if (uKeep <= 0.0 || q.z <= 0.0 || any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) return;
  vec4 old = texture(uOldLight, uv), was = texture(uOldPlace, uv);
  // Other ground behind: what was seen there says nothing about here.
  float same = 1.0 - smoothstep(0.10, 0.35, abs(was.r - place.r) / min(was.r, place.r));
  vec4 mean = sum / 9.0, spread = sqrt(max(square / 9.0 - mean * mean, 0.0)) * 1.6 + 0.004;
  old = mix(old, clamp(old, mean - spread, mean + spread), 0.85);
  float keep = uKeep * same;
  outLight = mix(light, old, keep);
  outPlace.b = mix(place.b, was.b, keep);
  outPlace.g = mix(place.g, min(was.g, 60000.0), keep * 0.5);
}`, ["uLight", "uPlace", "uOldLight", "uOldPlace", "uMoved", "uOldRight", "uOldTop", "uOldForward", "uKeep"]);

    lay = frame.pass(`#version 300 es
precision highp float;
in vec2 vUV;
${DEPTH_GLSL}
${AIR}
uniform sampler2D uColor, uLight, uPlace;
uniform float uGloom; // share of the light of the ground that comes straight from the sun
out vec4 outColor;
void main() {
  vec4 c = texelFetch(uColor, ivec2(gl_FragCoord.xy), 0);
  float d = texelFetch(uDepth, ivec2(gl_FragCoord.xy), 0).r;
  float scene = sceneAt(d, rayAt(vUV));
  // Of the four nearest rays, those that ended on the same thing count most.
  vec2 size = vec2(textureSize(uLight, 0)), at = vUV * size - 0.5, f = fract(at);
  ivec2 base = ivec2(floor(at)), most = ivec2(size) - 1;
  vec4 light = vec4(0.0);
  float lit = 0.0, sum = 0.0;
  for (int k = 0; k < 4; k++) {
    ivec2 o = ivec2(k & 1, k >> 1), i = clamp(base + o, ivec2(0), most);
    vec4 place = texelFetch(uPlace, i, 0);
    vec2 w = mix(1.0 - f, f, vec2(o));
    vec4 ray = texelFetch(uLight, i, 0);
    // What lies behind a cloud makes little difference to it.
    float hides = place.g < min(place.r, scene) ? 1.0 - ray.a : 0.0;
    float off = abs(place.r - scene) / min(place.r, scene) * (1.0 - 0.95 * sqrt(hides)), part = (w.x * w.y + 0.002) / (0.02 + off * off * 40.0);
    light += part * ray;
    lit += part * place.b;
    sum += part;
  }
  light /= sum;
  if (!isSky(d)) c.rgb *= mix(1.0, lit / sum, uGloom);
  outColor = vec4(c.rgb * light.a + light.rgb, c.a * light.a + 1.0 - light.a);
}`, ["uColor", "uLight", "uPlace", "uRadius", "uHigh", "uUp", "uSun", "uSea", "uGloom"]);
  };

  // ---------------- Each picture ----------------
  const pair = (w, h) => {
    const [a, b] = [frame.target(w, h, gl.RGBA16F), frame.texture(w, h, gl.RGBA16F, gl.NEAREST)];
    gl.bindFramebuffer(gl.FRAMEBUFFER, a.frame);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT1, gl.TEXTURE_2D, b, 0);
    gl.drawBuffers([gl.COLOR_ATTACHMENT0, gl.COLOR_ATTACHMENT1]);
    return { ...a, place: b };
  };
  let noise = null, rough = null, kept = [], last = null, picture = 0;
  const resize = (w, h) => {
    if (rough && rough.width === w && rough.height === h) return;
    for (const t of [rough, ...kept]) if (t) { frame.drop(t); gl.deleteTexture(t.place); }
    [rough, kept, last] = [pair(w, h), [pair(w, h), pair(w, h)], null];
  };

  // The plumes that show most from here
  const pickPlumes = (cam, reliefExag, radius) => {
    const km = (p) => v3Scale(v3Sub(p, cam.camPos), radius);
    return weather.volcanoes
      .map((v) => ({ ...v, far: Math.hypot(...km(v.at)), size: 0.5 + 5 * v.strength }))
      .filter((v) => v.far < 900 * v.size && v3Dot(v.at, cam.camDir) > 0)
      .sort((a, b) => a.far / a.size - b.far / b.size)
      .slice(0, MOST_PLUMES)
      .map((v) => {
        const lat = Math.asin(v.at[1]), lon = Math.atan2(v.at[2], v.at[0]);
        const [e, n] = sampleFlowField(state.windField, lat, lon), north = [-Math.sin(lat) * Math.cos(lon), Math.cos(lat), -Math.sin(lat) * Math.sin(lon)];
        const blow = Math.hypot(e, n) > 0.1 ? v3Add(v3Scale(v3Cross(north, v.at), e), v3Scale(north, n)) : north;
        return { ...v, vent: km(v3Scale(v.at, 1 + sampleSurfaceDisp(v.at, reliefExag))), wind: v3Norm(blow) };
      });
  };

  function run(ctx) {
    const { cam } = ctx, radius = state.params.planet.radius_km, high = (cam.camR - 1) * radius;
    // They would hide the ground from the brush.
    const withClouds = state.clouds !== false && !brushIsOpen(), withFog = state.fog !== false && high < 260;
    if (QUALITY === 0 || !ctx.natural || isCut() || !(withClouds || state.fog !== false)) { last = null; return; }
    if (weather.version !== state.version) loadWeather();
    if (!weather.ready) return;
    if (!noise) {
      noise = bakeNoise();
      buildLand();
      buildPasses();
    }
    if (!weather.baked) {
      bakeCover(noise);
      land.maps.fill(null);
    }
    if (withFog) followLand(ctx, radius);
    resize(Math.ceil(ctx.width / SHARE), Math.ceil(ctx.height / SHARE));
    picture++;

    // Winds carry clouds along the parallels, 12 m/s at the equator. Everything that must be exact is worked out here.
    const drift = ((ctx.time * 0.012) / radius) % (2 * Math.PI), [cd, sd] = [Math.cos(drift), Math.sin(drift)], c = cam.camPos;
    const carried = [cd * c[0] - sd * c[2], c[1], sd * c[0] + cd * c[2]];
    const wrap = (x) => x - Math.floor(x);
    let { loc } = march;
    const place = (loc) => {
      gl.uniform1f(loc.uRadius, radius);
      gl.uniform1f(loc.uHigh, high);
      gl.uniform3f(loc.uUp, ...cam.camDir);
      gl.uniform3f(loc.uSun, ...cam.lightDir);
      gl.uniform1i(loc.uSea, seaIsDrawn(state.view.layer, ctx.reliefExag) ? 1 : 0);
      gl.uniform1f(loc.uDay, state.showAxis ? -1 : 0.4 * Math.max(0, v3Dot(cam.camDir, cam.lightDir)));
    };
    frame.use(march, rough);
    place(loc);
    frame.bind(10, loc.uNoise, noise, gl.TEXTURE_3D);
    frame.bind(11, loc.uCover, cover.tex, gl.TEXTURE_CUBE_MAP);
    frame.bind(12, loc.uFloor, land.floor.tex, gl.TEXTURE_2D_ARRAY);
    frame.bind(13, loc.uShade, land.shade.tex, gl.TEXTURE_2D_ARRAY);
    if (withFog) {
      const from = land.maps.map((m) => v3Sub(cam.camPos, m.mid));
      gl.uniform4fv(loc.uMap, land.maps.flatMap((m, k) => [v3Dot(from[k], m.east) * radius, v3Dot(from[k], m.north) * radius, HALVES[k], 0]));
      gl.uniform3fv(loc.uMapEast, land.maps.flatMap((m) => m.east));
      gl.uniform3fv(loc.uMapNorth, land.maps.flatMap((m) => m.north));
    }
    gl.uniform3fv(loc.uAnchor, REPEATS.flatMap((size) => carried.map((x) => wrap((x * radius) / size))));
    gl.uniform2f(loc.uDrift, cd, sd);
    gl.uniform1f(loc.uTurn, picture % 1024);
    gl.uniform1f(loc.uCrowd, 0.72 + 0.28 * Math.max(0, Math.min(1, Math.log(Math.max(high, 1) / 25) / Math.log(20))));
    gl.uniform1f(loc.uTime, ctx.time);
    gl.uniform1f(loc.uClouds, withClouds ? 1 : 0);
    gl.uniform1f(loc.uFog, withFog ? 1 : 0);
    gl.uniform1f(loc.uPixel, (2 * ctx.tan[1]) / rough.height);
    const plumes = withFog ? pickPlumes(cam, ctx.reliefExag, radius) : [];
    gl.uniform1i(loc.uPlumes, plumes.length);
    if (plumes.length) {
      gl.uniform4fv(loc.uVent, plumes.flatMap((p) => [...p.vent, p.crater * radius]));
      gl.uniform4fv(loc.uWind, plumes.flatMap((p) => [...p.wind, p.strength]));
    }
    frame.draw();

    const moved = last ? v3Scale(v3Sub(cam.camPos, last.camPos), radius) : [0, 0, 0];
    const jumped = !last || Math.hypot(...moved) > 0.5 * state.altitude * radius + 0.05;
    const [old, now] = kept;
    frame.use(settle, now);
    loc = settle.loc;
    frame.bind(10, loc.uLight, rough.tex);
    frame.bind(11, loc.uPlace, rough.place);
    frame.bind(12, loc.uOldLight, old.tex);
    frame.bind(13, loc.uOldPlace, old.place);
    gl.uniform3f(loc.uMoved, ...moved);
    const was = last || cam;
    gl.uniform3f(loc.uOldRight, ...was.camRight);
    gl.uniform3f(loc.uOldTop, ...was.camUp);
    gl.uniform3f(loc.uOldForward, ...was.camFwd);
    gl.uniform1f(loc.uKeep, jumped ? 0 : 0.92);
    frame.draw();
    kept.reverse();
    last = cam;

    frame.use(lay, ctx.next());
    loc = lay.loc;
    frame.bind(10, loc.uColor, ctx.color);
    frame.bind(11, loc.uLight, now.tex);
    frame.bind(12, loc.uPlace, now.place);
    place(loc);
    const sunny = v3Dot(cam.camDir, cam.lightDir);
    gl.uniform1f(loc.uGloom, 0.6 * Math.max(0, Math.min(1, state.showAxis ? 1 : sunny / 0.2)));
    frame.draw();
  }
  frame.add("post", 30, run);
})();
