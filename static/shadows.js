// WorldForge — shadows of near things: boulders, trees, ledges, on the ground, on each other & on water.
//
// The sun looks at the ground around the camera through a few square maps, each about four times wider than the one
// before. A shader asks `sunReaches` how much of the disk of the sun shows from a place: it finds how far what hides
// the sun is, and the further it is, the wider & softer the edge of its shadow. The relief too far away for these
// maps has its own shadows, see SUN_SHADE in app.js. Loaded before app.js, whose shaders hold SHADOW_GLSL.

const SHADOW_MAPS = 5;
const SHADOW_BLOCK = 4; // texels of a map summed up by one of uNearBlocks, along each side
const SHADOW_GLSL = `
uniform highp sampler2DArrayShadow uNearMaps;
uniform highp sampler2DArray uNearBlocks; // depths closest to the sun & furthest from it, by blocks of texels
uniform mat4 uNearAt[${SHADOW_MAPS}]; // from a place relative to the camera to a map & its depth, all in 0..1
uniform vec3 uNearSize[${SHADOW_MAPS}]; // width & depth of what each map covers (radii), width of a texel (0..1)
uniform vec4 uNearSun; // half-width of the sun, widest blur (radii), samples, number of maps
vec2 sunDisk(int i, float count, float turn) { float a = float(i) * 2.39996 + turn; return vec2(cos(a), sin(a)) * sqrt((float(i) + 0.5) / count); }
struct NearMap { vec3 at; vec2 lean; float bias; };
// A place in a map, and how its surface goes down across it, so that it does not hide the sun from itself
NearMap nearMap(int k, vec3 rel, vec3 n) {
  NearMap m;
  m.at = (uNearAt[k] * vec4(rel, 1.0)).xyz;
  vec3 s = mat3(uNearAt[k]) * n * vec3(uNearSize[k].xx, uNearSize[k].y);
  vec2 lean = -s.xy / (s.z < 0.0 ? min(s.z, -0.05) : max(s.z, 0.05));
  lean *= min(1.0, 4.0 / max(length(lean), 1e-4));
  float across = uNearSize[k].x / uNearSize[k].y;
  m.lean = lean * across;
  m.bias = (0.8 + 0.4 * length(lean)) * uNearSize[k].z * across;
  return m;
}
// Sum of the distances to what hides the sun, and how many samples found something
vec2 sunHiders(int k, NearMap m, float reach, int count, float turn) {
  vec2 found = vec2(0.0);
  for (int i = 0; i < count; i++) {
    vec2 o = sunDisk(i, float(count), turn) * reach;
    vec2 block = textureLod(uNearBlocks, vec3(m.at.xy + o, float(k)), 0.0).xy;
    float here = m.at.z + dot(m.lean, o) - m.bias, there = block.y < here ? block.y : block.x;
    if (there < here) found += vec2((here - there) * uNearSize[k].y, 1.0);
  }
  return found;
}
// Share of the sun seen from a place relative to the camera, on a surface turned to n. Among leaves, which let some
// light through & are drawn on sheets that cross each other, what stands closer than "veil" hides only part of it.
float sunReaches(vec3 rel, vec3 n, float veil) {
  int count = int(uNearSun.w), k = 0;
  if (count == 0) return 1.0;
  float spin = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))), turn = spin * 6.2831853, edge = 0.0;
  for (; k < count; k++) {
    vec2 off = abs((uNearAt[k] * vec4(rel, 1.0)).xy - 0.5);
    edge = max(off.x, off.y);
    if (edge < 0.47 - 0.05 * spin) break;
  }
  if (k == count) return 1.0;
  float lost = k == count - 1 ? smoothstep(0.34, 0.42, edge) : 0.0;
  NearMap m = nearMap(k, rel, n);
  float blur = 0.0, samples = veil > 0.0 ? 0.6 * uNearSun.z : uNearSun.z;
  int from = k;
  if (uNearSun.y < 3.0 * uNearSize[k].z * uNearSize[k].x) samples = 0.45 * uNearSun.z; // too coarse to tell sharp edges from soft ones
  else {
    // What is far away & spreads wide is looked for in a coarser map, what touches the place in the finest one.
    int wide = k, few = veil > 0.0 ? 6 : 10;
    while (wide + 1 < count && uNearSun.y > 14.0 * uNearSize[wide].z * uNearSize[wide].x) wide++;
    NearMap w = m;
    if (wide != k) w = nearMap(wide, rel, n);
    vec2 found = sunHiders(wide, w, max(uNearSun.y / uNearSize[wide].x, 2.0 * uNearSize[wide].z), few, turn);
    vec2 touching = wide == k ? vec2(0.0) : sunHiders(k, m, 5.0 * uNearSize[k].z, 5, turn);
    if (found.y + touching.y < 0.5) return 1.0;
    float far = mix(found.x / max(found.y, 1.0), touching.x / max(touching.y, 1.0), found.y < 0.5 ? 1.0 : touching.y / 5.0);
    blur = min(far * uNearSun.x, uNearSun.y);
    while (from + 1 < count && blur > (6.0 + 2.0 * spin) * uNearSize[from].z * uNearSize[from].x) from++;
    if (from != k) m = nearMap(from, rel, n);
  }
  samples = floor(samples);
  float reach = max(blur / uNearSize[from].x, 1.1 * uNearSize[from].z), seen = 0.0;
  for (int i = 0; i < int(samples); i++) {
    vec2 o = sunDisk(i, samples, turn) * reach;
    // Each sample leaves out what is closer than some part of the veil.
    float skip = m.bias + veil / uNearSize[from].y * fract(float(i) * 0.618034 + spin);
    seen += textureGrad(uNearMaps, vec4(m.at.xy + o, float(from), m.at.z + dot(m.lean, o) - skip), vec2(0.0), vec2(0.0));
  }
  return mix(1.0, seen / samples, 1.0 - lost);
}
float sunReaches(vec3 rel, vec3 n) { return sunReaches(rel, n, 0.0); }
`;

const nearSun = (() => {
  const UNIT = 12; // texture units: the maps, then their blocks
  const SUN_WIDTH = 0.0075; // half of the disk of the sun, 1.6 times the real one
  const HIGHEST = 4500; // m above the ground, where the shadows of the relief are enough
  const WHOLE = 75; // m: closer maps hold whole trees, the others their pictures
  const known = new Map(); // places of the uniforms of each program
  // Bound where there are no maps: the card refuses to draw with textures of another kind, even if they are not read.
  let empty = null;
  const makeEmpty = () => [gl.DEPTH_COMPONENT24, gl.RG32F].map((format) => {
    const tex = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + UNIT);
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, tex);
    gl.texStorage3D(gl.TEXTURE_2D_ARRAY, 1, format, 1, 1, 1);
    for (const f of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D_ARRAY, f, gl.NEAREST);
    if (format === gl.DEPTH_COMPONENT24) gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_COMPARE_MODE, gl.COMPARE_REF_TO_TEXTURE);
    gl.activeTexture(gl.TEXTURE0);
    return tex;
  });
  let tools = null, gear = null, maps = [], sun = null, count = 0, marks = 0;

  // ---------------- What draws the maps ----------------
  const makeGear = () => {
    const size = QUALITY === 2 ? 2048 : 1024, blocks = size / SHADOW_BLOCK, total = QUALITY === 2 ? SHADOW_MAPS : 3;
    const stack = (format, width) => {
      const tex = gl.createTexture();
      gl.activeTexture(gl.TEXTURE0 + UNIT);
      gl.bindTexture(gl.TEXTURE_2D_ARRAY, tex);
      gl.texStorage3D(gl.TEXTURE_2D_ARRAY, 1, format, width, width, total);
      for (const side of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D_ARRAY, side, gl.CLAMP_TO_EDGE);
      for (const f of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D_ARRAY, f, gl.NEAREST);
      return tex;
    };
    const depth = stack(gl.DEPTH_COMPONENT24, size), summed = stack(gl.RG32F, blocks);
    const layer = (tex, at, k, width) => {
      const into = { frame: gl.createFramebuffer(), width, height: width };
      gl.bindFramebuffer(gl.FRAMEBUFFER, into.frame);
      gl.framebufferTextureLayer(gl.FRAMEBUFFER, at, tex, 0, k);
      if (at === gl.DEPTH_ATTACHMENT) gl.drawBuffers([gl.NONE]);
      return into;
    };
    const layers = Array.from({ length: total }, (_, k) => ({ depth: layer(depth, gl.DEPTH_ATTACHMENT, k, size), summed: layer(summed, gl.COLOR_ATTACHMENT0, k, blocks) }));
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);

    return { quality: QUALITY, size, total, depth, summed, layers };
  };
  const makeTools = () => {
    const places = ["uViewProjRot", "uCenter", "uFromCam", "uFace", "uOrigin", "uStep", "uReliefScale"];
    return {
      ground: linkProgram(VS_SRC, `#version 300 es
void main() {}`, [...places, "uLifted", "uLift", "uLiftFine", "uGround", "uMetre", "uSpacing"]),
      sum: frame.pass(`#version 300 es
precision highp float;
uniform highp sampler2DArray uMaps;
uniform float uLayer;
out vec4 outColor;
void main() {
  ivec2 at = ivec2(gl_FragCoord.xy) * ${SHADOW_BLOCK};
  float near = 1.0, far = 0.0;
  for (int i = 0; i < ${SHADOW_BLOCK * SHADOW_BLOCK}; i++) {
    float d = texelFetch(uMaps, ivec3(at + ivec2(i % ${SHADOW_BLOCK}, i / ${SHADOW_BLOCK}), int(uLayer)), 0).r;
    near = min(near, d);
    if (d < 1.0) far = max(far, d);
  }
  outColor = vec4(near, near < 1.0 ? far : 1.0, 0.0, 1.0);
}`, ["uMaps", "uLayer"]),
    };
  };

  const makeTouch = () => frame.pass(`#version 300 es
precision highp float;
in vec2 vUV;
uniform vec3 uLightDir;
uniform float uMetre;
out vec4 outColor;
${LIGHT_GLSL}
${DEPTH_GLSL}
${SHADOW_GLSL}
float depthAt(ivec2 p) { return texelFetch(uDepth, p, 0).r; }
void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  float d = depthAt(p);
  vec3 here = placeAt(vUV, d);
  float away = alongView(d), near = 1.0 - smoothstep(250.0, 500.0, away / uMetre);
  if (isSky(d) || near <= 0.0) discard;
  // Side of the surface (lengths are too small to be multiplied): of the two neighbors along each axis, the one at the closest depth
  vec2 px = 1.0 / vec2(textureSize(uDepth, 0));
  float l = depthAt(p - ivec2(1, 0)), r = depthAt(p + ivec2(1, 0)), b = depthAt(p - ivec2(0, 1)), t = depthAt(p + ivec2(0, 1));
  vec3 ax = abs(l - d) < abs(r - d) ? here - placeAt(vUV - vec2(px.x, 0.0), l) : placeAt(vUV + vec2(px.x, 0.0), r) - here;
  vec3 ay = abs(b - d) < abs(t - d) ? here - placeAt(vUV - vec2(0.0, px.y), b) : placeAt(vUV + vec2(0.0, px.y), t) - here;
  vec3 n = normalize(cross(normalize(ax), normalize(ay))), L = normalize(uLightDir), up = normalize(uCamPos + here);
  float facing = dot(n, L);
  if (facing < 0.05) discard;
  // Towards the sun, over about 25 pixels
  float reach = 0.022 * away, hidden = 0.0, spin = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
  vec3 from = here + n * away * 0.0012;
  for (int i = 0; i < 10; i++) {
    float s = (float(i) + 0.3 + 0.7 * spin) / 10.0;
    vec3 q = from + L * reach * s;
    float deep = dot(q, uForward);
    vec2 at = vec2(dot(q, uRight), dot(q, uTop)) / (deep * uLens.xy) * 0.5 + 0.5;
    float over = deep - alongView(depthAt(ivec2(at / px)));
    if (over > 0.0006 * away && over < 0.35 * reach) { hidden = 1.0 - s * s; break; }
  }
  if (hidden <= 0.0) discard;
  // Only the light of the sun is lost, where it came.
  vec3 sun = sunLight(up, L) * facing * sunReaches(here, n);
  outColor = vec4(1.0 - 0.8 * hidden * near * sun / (sun + skyLight(n, up, L)), 1.0);
}`, ["uLightDir", "uMetre"]);

  // ---------------- What casts shadows ----------------
  // Tiles of the ground around a map: those on screen as they are drawn, and beyond them the best at hand
  const groundOf = (map, drawList, reliefExag) => {
    const key = (face, level, x, y) => ((face * 32 + level) * 131072 + x) * 131072 + y;
    const drawn = new Map(), above = new Set(), found = [];
    for (const item of drawList) {
      let x = Math.round((item.u0 + 1) / item.step), y = Math.round((item.v0 + 1) / item.step), level = item.level;
      const at = key(item.face, level, x, y);
      if (item.part) {
        if (!drawn.has(at)) drawn.set(at, new Set());
        drawn.get(at).add(item.part);
        above.add(at);
      } else drawn.set(at, null);
      while (--level >= 0) {
        const up = key(item.face, level, (x >>= 1), (y >>= 1));
        if (above.has(up)) break;
        above.add(up);
      }
    }
    const { version, layer } = state.view, { quadrants, sixteenths } = patchGrid;
    const visit = (face, level, x, y) => {
      const entry = state.tileCache.get(tileKey(version, layer, face, level, x, y));
      if (entry?.state !== "ready") return false;
      const step = 2 / (1 << level), u0 = -1 + x * step, v0 = -1 + y * step;
      const mid = cubeToSphere(face, u0 + step / 2, v0 + step / 2), lift = 1 + 0.5 * (entry.minH + entry.maxH) * reliefExag;
      const radius = 0.75 * step + 0.6 * (entry.maxH - entry.minH) * reliefExag;
      if (!map.holds(v3Scale(mid, lift), radius)) return true;
      entry.lastUsed = state.frameCounter;
      const at = key(face, level, x, y), tile = { face, level, u0, v0, step, entry, mid };
      if (drawn.get(at) === null) return found.push({ ...tile, sunk: 0 });
      const seen = above.has(at), parts = drawn.get(at);
      // Out of sight, only as fine as its shadow can show, and a little lower than it may really be
      const sunk = (0.8 * step) / (TILE_MESH_RES - 1);
      if (!seen && (level >= MAX_LOD_LEVEL || step / (TILE_MESH_RES - 1) < 4 * map.texel)) return found.push({ ...tile, sunk });
      const missing = [];
      for (let q = 0; q < 4; q++) {
        const qx = x * 2 + (q & 1), qy = y * 2 + (q >> 1);
        if (parts?.has(quadrants[q])) found.push({ ...tile, part: quadrants[q], sunk: 0 });
        else if (visit(face, level + 1, qx, qy)) continue;
        else if (!seen) missing.push(quadrants[q]);
        else {
          const own = [];
          for (let k = 0; k < 4; k++) {
            const gx = qx * 2 + (k & 1), gy = qy * 2 + (k >> 1), part = sixteenths[(gy - y * 4) * 4 + (gx - x * 4)];
            if (parts?.has(part)) found.push({ ...tile, part, sunk: 0 });
            else if (!visit(face, level + 2, gx, gy)) own.push(part);
          }
          if (own.length === 4) missing.push(quadrants[q]);
          else for (const part of own) found.push({ ...tile, part, sunk });
        }
      }
      if (missing.length === 4) found.push({ ...tile, sunk });
      else for (const part of missing) found.push({ ...tile, part, sunk });
      return true;
    };
    for (let face = 0; face < 6; face++) visit(face, 0, 0, 0);
    return found;
  };

  const drawGround = (map, ctx) => {
    const { program, loc: at } = tools.ground, { cam } = ctx, look = map.look(cam, true), sunk = new Float32Array(look);
    gl.useProgram(program);
    gl.bindVertexArray(patchGrid.vao);
    gl.uniform1f(at.uReliefScale, ctx.reliefExag);
    gl.enableVertexAttribArray(2);
    gl.enableVertexAttribArray(3);
    // Only the sides turned away from the sun: they cast the same shadows, and lit ones never hide themselves.
    gl.enable(gl.CULL_FACE);
    gl.cullFace(gl.FRONT);
    for (const t of groundOf(map, ctx.drawList, ctx.reliefExag)) {
      sunk[14] = look[14] + (2 * t.sunk) / map.deep;
      gl.uniformMatrix4fv(at.uViewProjRot, false, sunk);
      gl.uniform1i(at.uFace, t.face);
      gl.uniform3f(at.uCenter, ...t.mid);
      gl.uniform3f(at.uFromCam, ...v3Sub(t.mid, cam.camPos));
      gl.uniform2f(at.uOrigin, t.u0, t.v0);
      gl.uniform1f(at.uStep, t.step);
      gl.bindBuffer(gl.ARRAY_BUFFER, t.entry.heightBuf);
      gl.vertexAttribPointer(2, 3, gl.FLOAT, false, 16, 0);
      gl.vertexAttribPointer(3, 1, gl.FLOAT, false, 16, 12);
      lifts.draw(at, t);
    }
    gl.cullFace(gl.BACK);
    gl.disable(gl.CULL_FACE);
  };

  const drawPlants = (map, ctx) => {
    map.sways = castPlants(ctx.drawList.scatter, map.look(ctx.cam, true), { ...ctx.cam, lightDir: map.sun.L }, ctx.reliefExag, { whole: map.depth < WHOLE, holds: map.holds });
  };

  // ---------------- The maps ----------------
  // A map stays where it was drawn until the camera nears its edges. Its center moves by whole texels, or the edges
  // of the shadows would crawl.
  const makeMap = (index, { cam, tan }, depth, metre) => {
    const ahead = 0.62 * depth; // the camera itself stays well inside
    const least = 1.2 * Math.hypot(depth - ahead, depth * Math.hypot(...tan));
    const half = 2 ** (Math.ceil(4 * Math.log2(least)) / 4), texel = (2 * half) / gear.size;
    const from = v3Sub(v3Add(cam.camPos, v3Scale(cam.camFwd, ahead)), sun.anchor);
    const { X, Y, L } = sun, snap = (v) => Math.round(v / texel) * texel;
    const center = v3Add(sun.anchor, v3Add(v3Add(v3Scale(X, snap(v3Dot(from, X))), v3Scale(Y, snap(v3Dot(from, Y)))), v3Scale(L, v3Dot(from, L))));
    // Towards the sun, far enough for the trees that stand there
    const top = half + Math.min(700, 45 / Math.max(0.05, sun.high)) * metre, deep = top + 1.1 * half;
    return {
      index, center, half, texel, deep, sun, metre, depth: depth / metre,
      holds(p, radius) {
        const x = p[0] - center[0], y = p[1] - center[1], z = p[2] - center[2], r = half + radius;
        if (Math.abs(x * X[0] + y * X[1] + z * X[2]) > r || Math.abs(x * Y[0] + y * Y[1] + z * Y[2]) > r) return false;
        const up = x * L[0] + y * L[1] + z * L[2];
        return up < top + radius && up > -r;
      },
      // From a place relative to the camera to the map: in -1..1 to draw it, in 0..1 to read it
      look(cam_, drawing) {
        const d = v3Sub(cam_.camPos, center), k = drawing ? 1 : 0.5, a = drawing ? 0 : 0.5, s = k / half, z = (2 * k) / deep;
        return [
          X[0] * s, Y[0] * s, -L[0] * z, 0, X[1] * s, Y[1] * s, -L[1] * z, 0, X[2] * s, Y[2] * s, -L[2] * z, 0,
          a + v3Dot(d, X) * s, a + v3Dot(d, Y) * s, (top - v3Dot(d, L)) * z - (drawing ? 1 : 0), 1,
        ];
      },
    };
  };

  const drawMap = (map, ctx) => {
    const layer = gear.layers[map.index];
    gl.bindFramebuffer(gl.FRAMEBUFFER, layer.depth.frame);
    gl.viewport(0, 0, gear.size, gear.size);
    gl.enable(gl.DEPTH_TEST);
    gl.clear(gl.DEPTH_BUFFER_BIT);
    drawGround(map, ctx);
    if (state.showPlants) drawPlants(map, ctx);
    gl.bindVertexArray(null);

    const { loc: at } = tools.sum;
    frame.use(tools.sum, layer.summed);
    frame.bind(UNIT, at.uMaps, gear.depth, gl.TEXTURE_2D_ARRAY);
    // Depths can be read as they are, or compared & blended, not both at once.
    const reading = (mode, filter) => {
      gl.activeTexture(gl.TEXTURE0 + UNIT);
      gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_COMPARE_MODE, mode);
      for (const f of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D_ARRAY, f, filter);
    };
    reading(gl.NONE, gl.NEAREST);
    gl.uniform1f(at.uLayer, map.index);
    frame.draw();
    reading(gl.COMPARE_REF_TO_TEXTURE, gl.LINEAR);
    maps[map.index] = map;
  };

  const self = {
    update(ctx) {
      const { cam, drawList } = ctx, metre = 1 / (state.params.planet.radius_km * 1000);
      const above = Math.max(0, cam.camR - 1 - cam.camGroundDisp) / metre, high = v3Dot(cam.lightDir, cam.camDir);
      if (!QUALITY || !ctx.natural || !ctx.reliefExag || isCut() || above > HIGHEST || high < 0.03) {
        count = 0;
        maps = [];
        return;
      }
      tools ||= makeTools();
      if (gear?.quality !== QUALITY) {
        for (const tex of gear ? [gear.depth, gear.summed] : []) gl.deleteTexture(tex);
        for (const l of gear ? gear.layers : []) for (const into of [l.depth, l.summed]) gl.deleteFramebuffer(into.frame);
        [gear, maps] = [makeGear(), []];
      }
      count = gear.total;
      // The sun follows the camera around the planet: it is kept until this shows.
      if (!sun || Math.hypot(...v3Sub(sun.L, cam.lightDir)) > 6e-4) {
        const L = cam.lightDir, X = v3Norm(v3Cross(Math.abs(L[1]) > 0.9 ? [1, 0, 0] : [0, 1, 0], L));
        sun = { L, X, Y: v3Cross(L, X), anchor: cam.camPos, high };
      }
      // Tells whether the tiles on screen are still the same
      let stamp = state.showPlants ? 1 : 0;
      for (const { entry, part } of [...drawList, ...drawList.scatter]) stamp = (stamp * 31 + (entry.mark ||= ++marks) * 7 + (part ? part.offset : 0)) % 1e9;

      // Under 40 m, there may be trees right in front of the camera.
      const first = Math.max(8, 1.6 * (above - 35)), last = Math.min(9000, Math.max(1800, 40 * above));
      const wanted = Array.from({ length: count }, (_, k) => {
        const map = makeMap(k, ctx, first * (last / first) ** (k / (count - 1)) * metre, metre), old = maps[k];
        if (!old) return { map, hurry: Infinity };
        const away = Math.hypot(...v3Sub(map.center, old.center)) / map.half, size = Math.abs(Math.log2(map.half / old.half));
        const waiting = (state.frameCounter - old.drawn) / count;
        // Leaves move: their shadows follow in the closest maps.
        const moves = old.sways && state.frameCounter - old.drawn >= 3 + 5 * k;
        const hurry = away > 0.4 || size > 0.6 ? Infinity : (away > 0.07 || size > 0.1 ? 1 + away * 10 : 0) + (old.sun !== sun || old.stamp !== stamp ? waiting : 0) + (moves ? 0.5 : 0);
        return { map, hurry };
      });
      let budget = 2;
      for (const { map, hurry } of wanted.sort((a, b) => b.hurry - a.hurry)) {
        if (hurry <= 0 || (budget-- <= 0 && hurry < Infinity)) break;
        Object.assign(map, { stamp, drawn: state.frameCounter });
        drawMap(map, ctx);
      }
    },
    // Shadows a few pixels long, too thin for the maps, where things touch: seen from the depth of the picture itself
    touch(ctx) {
      if (!count || QUALITY < 2) return;
      tools.touch ||= makeTouch();
      const { loc: at } = tools.touch;
      frame.use(tools.touch, ctx.scene);
      self.lend(tools.touch.program);
      gl.uniform3f(at.uLightDir, ...ctx.cam.lightDir);
      gl.uniform1f(at.uMetre, maps[0].metre);
      gl.enable(gl.BLEND);
      gl.blendFuncSeparate(gl.ZERO, gl.SRC_COLOR, gl.ZERO, gl.ONE);
      gl.depthMask(false);
      frame.draw();
      gl.depthMask(true);
      gl.disable(gl.BLEND);
    },
    // Gives the maps to the program in use, whose shader holds SHADOW_GLSL
    lend(program) {
      const names = ["uNearMaps", "uNearBlocks", "uNearAt", "uNearSize", "uNearSun"];
      if (!known.has(program)) known.set(program, Object.fromEntries(names.map((n) => [n, gl.getUniformLocation(program, n)])));
      const at = known.get(program), cam = state.lastCam;
      gl.uniform1i(at.uNearMaps, UNIT);
      gl.uniform1i(at.uNearBlocks, UNIT + 1);
      gl.uniform4f(at.uNearSun, SUN_WIDTH, count ? 0.5 * maps[0].metre : 0, QUALITY === 2 ? 18 : 10, count);
      (count ? [gear.depth, gear.summed] : (empty ??= makeEmpty())).forEach((tex, i) => {
        gl.activeTexture(gl.TEXTURE0 + UNIT + i);
        gl.bindTexture(gl.TEXTURE_2D_ARRAY, tex);
      });
      gl.activeTexture(gl.TEXTURE0);
      if (!count) return;
      gl.uniformMatrix4fv(at.uNearAt, false, maps.flatMap((m) => m.look(cam, false)));
      gl.uniform3fv(at.uNearSize, maps.flatMap((m) => [2 * m.half, m.deep, 1 / gear.size]));
    },
  };
  // render.js & trees.js come later.
  document.addEventListener("DOMContentLoaded", () => {
    frame.add("shadow", 0, (ctx) => self.update(ctx));
    frame.add("opaque", 0, (ctx) => self.touch(ctx));
  });
  return self;
})();
