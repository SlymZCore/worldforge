// WorldForge — light of the sky that hollows & contacts miss, from the depth of the picture. See render.js.
//
// Around each pixel, a few slices of space are searched at growing distances, from the next pixel to a few hundred
// meters. Each thing found hides a part of the half-circle of sky of its slice, noted in 32 bits: things have a
// thickness, so that light passes behind a trunk or a ridge. The parts are cut so that each lights the ground as much.
// Successive pictures search other slices & are averaged. The shaders of the ground & plants then read the result one
// picture later, through ambientOpen() of light.js: only the light of the sky is dimmed, never that of the sun.

const occlusion = (() => {
  const FAR_M = 300; // nothing further away hides the sky: uLight takes care of mountains
  const LEVELS = 6;
  const DEPTH_UNIT = 1 / 256; // half floats then reach from the feet to the other side of the planet
  const UNIT = 14; // where the ground & plants find the result

  const own = {
    // One over the depth, in 1/m: it changes evenly across a flat surface, whatever its slope, so that its
    // averages stay on it. 0 in the sky.
    inverse: frame.pass(`#version 300 es
precision highp float;
${DEPTH_GLSL}
uniform int uSkip;
uniform float uMetre;
out float outInverse;
void main() {
  float d = texelFetch(uDepth, min(ivec2(gl_FragCoord.xy) * uSkip, textureSize(uDepth, 0) - 1), 0).r;
  outInverse = isSky(d) ? 0.0 : uMetre / alongView(d);
}`, ["uSkip", "uMetre"]),

    // Averages of what lies behind: thin things close to the eye vanish from the coarser levels.
    coarser: frame.pass(`#version 300 es
precision highp float;
uniform highp sampler2D uFiner;
uniform ivec2 uLast; // last texel of the finer level
out float outInverse;
void main() {
  ivec2 at = ivec2(gl_FragCoord.xy) * 2;
  vec4 v;
  for (int k = 0; k < 4; k++) v[k] = texelFetch(uFiner, min(at + ivec2(k & 1, k >> 1), uLast), 0).r;
  float back = min(min(v.x, v.y), min(v.z, v.w));
  vec4 share = 1.0 - smoothstep(0.03, 0.15, v / max(back, 1e-12) - 1.0);
  outInverse = back <= 0.0 ? 0.0 : dot(v, share) / dot(share, vec4(1.0));
}`, ["uFiner", "uLast"]),

    search: frame.pass(`#version 300 es
precision highp float;
precision highp int;
${DEPTH_GLSL}
uniform highp sampler2D uInverse;
uniform highp sampler2D uPast;
uniform mat4 uPastView;
uniform vec4 uMoved; // way of the camera since the last picture, and 1 if there is one
uniform vec4 uScale; // 1 m, unit of the depths kept, how unsure they are (1/m), pixels skipped
uniform vec2 uFull; // size of the picture
uniform ivec3 uTries; // slices, steps, number of the picture
uniform float uMost; // pictures averaged
out vec4 outOpen; // share of the sky, depth, pictures averaged, slope across a pixel

const float PI = 3.14159265;
float grain(vec2 p) { return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715)))); }
int bitsIn(uint v) {
  v -= (v >> 1) & 0x55555555u;
  v = (v & 0x33333333u) + ((v >> 2) & 0x33333333u);
  return int((((v + (v >> 4)) & 0x0F0F0F0Fu) * 0x01010101u) >> 24);
}
float angle(float c) { // arc cosine, to 0.001
  float x = abs(c), a = (1.5707288 + x * (-0.2121144 + x * (0.0742610 - 0.0187293 * x))) * sqrt(max(1.0 - x, 0.0));
  return c < 0.0 ? PI - a : a;
}
// Drivers do not agree on what textureSize() says of the coarser levels.
ivec2 lastOf(int level) { return max(textureSize(uInverse, 0) >> level, 1) - 1; }
vec2 pixel; // width & height of a pixel 1 m away
// Place of a texel seen from the camera (m): right, up, forward
vec3 placeOf(ivec2 q, int level, float inverse) {
  return vec3(((vec2(q) + 0.5) * float(1 << level) * uScale.w - 0.5 * uFull * (1.0 + uShift)) * pixel, 1.0) / inverse;
}
vec3 normalAt(ivec2 at, int level) {
  ivec2 last = lastOf(level), c = min(at >> level, last);
  float m = texelFetch(uInverse, c, level).r;
  vec3 here = placeOf(c, level, m), along[2];
  for (int k = 0; k < 2; k++) {
    ivec2 e = k == 0 ? ivec2(1, 0) : ivec2(0, 1), qa = max(c - e, ivec2(0)), qb = min(c + e, last);
    float a = texelFetch(uInverse, qa, level).r, b = texelFetch(uInverse, qb, level).r;
    // The neighbor on the same surface is the closest in depth.
    bool before = (abs(a - m) < abs(b - m) && qa != c) || qb == c;
    along[k] = before ? here - placeOf(qa, level, a) : placeOf(qb, level, b) - here;
  }
  vec3 n = normalize(cross(along[1], along[0]));
  return dot(n, here) > 0.0 ? -n : n;
}

void main() {
  ivec2 at = ivec2(gl_FragCoord.xy), size = textureSize(uInverse, 0);
  float inverse = texelFetch(uInverse, at, 0).r;
  outOpen = vec4(1.0, 1e4, 0.0, 0.0);
  if (inverse <= 0.0) return;
  pixel = 2.0 * uLens.xy / uFull;
  float z = 1.0 / inverse, wide = pixel.x * uScale.w * z; // m per texel
  vec3 P = placeOf(at, 0, inverse), V = -normalize(P);

  // Far away, neighbors differ by less than the depth can tell: normals are taken further apart, then given up.
  float unsure = uScale.z * z * z / wide;
  float seed = grain(vec2(at) + 5.588238 * float(uTries.z & 63)), seed2 = fract(grain(vec2(at.yx) + 47.0 + 3.7 * float(uTries.z & 63)) + 0.61803 * float(uTries.z & 63));
  float coarse = 0.5 * log2(max(unsure / 0.03, 1.0));
  vec3 N = normalAt(at, int(min(coarse + seed2, 4.0)));
  float reach = min(${FAR_M}.0 / wide, 0.35 * float(size.y));
  float known = (1.0 - smoothstep(3.0, 4.5, coarse)) * smoothstep(5.0, 14.0, reach);

  float open = 1.0;
  if (known > 0.0) {
    float seen = 0.0, total = 0.0;
    float R = reach * wide;
    for (int i = 0; i < uTries.x; i++) {
      float turn = (float(i) + seed) * PI / float(uTries.x);
      vec2 way = vec2(cos(turn), sin(turn));
      vec3 T = vec3(way, 0.0);
      T -= V * dot(T, V);
      vec3 axis = normalize(cross(T, V)), flatN = N - axis * dot(N, axis);
      float len = max(length(flatN), 1e-4);
      // Angles are counted from the eye; the half-circle of sky is centered on the normal.
      float lean = sign(dot(T, flatN)) * angle(clamp(dot(flatN, V) / len, -1.0, 1.0));
      float sinLean = sin(lean), zero = -0.25 * cos(lean);
      vec2 ends = lean + vec2(-0.5, 0.5) * PI;
      // Light received from the directions below each angle, a cosine law over the sphere
      vec2 area = sign(ends) * (-0.25 * cos(2.0 * ends - lean) + 0.5 * ends * sinLean - zero);
      float all = max(area.y - area.x, 1e-4);

      uint hidden = 0u;
      for (int side = 0; side < 2; side++) {
        float s = side == 0 ? 1.0 : -1.0;
        for (int j = 0; j < uTries.y; j++) {
          float far = 1.3 * pow(reach / 1.3, (float(j) + fract(seed2 + 0.5 * float(side) + 0.37 * float(i))) / float(uTries.y));
          int level = clamp(int(log2(far) - 2.5), 0, ${LEVELS - 1});
          ivec2 q = at + ivec2(round(way * s * far));
          if (q.x < 0 || q.y < 0 || q.x >= size.x || q.y >= size.y) break;
          q = min(q >> level, lastOf(level));
          float there = texelFetch(uInverse, q, level).r;
          if (there <= 0.0) continue;
          vec3 S = placeOf(q, level, there) - P;
          // Steps of the depth are no relief.
          S -= V * clamp(dot(S, V), 0.0, 2.0 * uScale.z * z * z);
          float away = length(S);
          // What hardly rises above the ground around hides next to nothing. Seen at a low angle, the texel that is
          // read, a little beside the slice, would make it hide a lot.
          float weight = (1.0 - smoothstep(0.35 * R, R, away)) * smoothstep(0.03, 0.18, dot(S, N) / away);
          if (weight <= 0.0) continue;
          // What stands there is about as thick as it is far on the screen.
          vec3 behind = S - V * (0.4 + far * wide);
          float front = angle(clamp(dot(S, V) / away, -1.0, 1.0)), back = angle(clamp(dot(behind, V) / length(behind), -1.0, 1.0));
          vec2 span = clamp(s * vec2(mix(back, front, weight), back), ends.x, ends.y);
          if (s < 0.0) span = span.yx;
          vec2 part = (sign(span) * (-0.25 * cos(2.0 * span - lean) + 0.5 * span * sinLean - zero) - area.x) / all;
          ivec2 cell = clamp(ivec2(floor(part * 32.0 + fract(seed + seed2))), 0, 32);
          int count = cell.y - cell.x;
          if (count <= 0) continue;
          uint bits = (count >= 32 ? 0xFFFFFFFFu : (1u << count) - 1u) << cell.x;
          hidden |= bits;
        }
      }
      seen += (1.0 - float(bitsIn(hidden)) / 32.0) * len * all;
      total += len * all;
    }
    open = mix(1.0, seen / total, known);
  }

  // Average with what the last pictures found at the same place
  float tilt = clamp(dot(N, V), 0.05, 1.0), slope = pixel.x * uScale.w * sqrt(1.0 - tilt * tilt) / tilt;
  vec3 rel = (uRight * P.x + uTop * P.y + uForward * P.z) * uScale.x + uMoved.xyz;
  vec4 clip = uPastView * vec4(rel, 1.0);
  float age = 0.0;
  if (uMoved.w > 0.5 && clip.w > 0.0) {
    // Each picture is drawn a little aside: this way, what stands still keeps to its pixel.
    vec2 p = ((clip.xy / clip.w + uShift) * 0.5 + 0.5) * vec2(size) - 0.5, i = floor(p), f = p - i;
    float depth = clip.w / uScale.x * uScale.y, total = 0.0;
    vec3 old = vec3(0.0);
    for (int k = 0; k < 4; k++) {
      ivec2 o = ivec2(k & 1, k >> 1), q = ivec2(i) + o;
      if (q.x < 0 || q.y < 0 || q.x >= size.x || q.y >= size.y) continue;
      vec4 t = texelFetch(uPast, q, 0);
      vec2 near = mix(1.0 - f, f, vec2(o));
      float share = near.x * near.y * step(abs(t.y / depth - 1.0), 0.01 + 2.0 * slope);
      old += t.xyz * share;
      total += share;
    }
    if (total <= 0.05) {
      // On the edge of things, a pixel shows one or the other in turn: a neighbor remembers what lies here.
      ivec2 mid = ivec2(round(p));
      for (int k = 0; k < 9; k++) {
        vec4 t = texelFetch(uPast, clamp(mid + ivec2(k % 3, k / 3) - 1, ivec2(0), size - 1), 0);
        float share = step(abs(t.y / depth - 1.0), 0.01 + 3.0 * slope);
        old += t.xyz * share;
        total += share;
      }
    }
    if (total > 0.05) {
      age = min(old.z / total, uMost - 1.0);
      open = mix(old.x / total, open, 1.0 / (age + 1.0));
    }
  }
  outOpen = vec4(open, z * uScale.y, age + 1.0, slope);
}`, ["uInverse", "uPast", "uPastView", "uMoved", "uScale", "uFull", "uTries", "uMost"]),

    // Removes the grain that is left, across what lies at the same depth. The wider, the fewer pictures were averaged.
    smooth: frame.pass(`#version 300 es
precision highp float;
uniform highp sampler2D uFound;
out vec4 outOpen;
void main() {
  ivec2 at = ivec2(gl_FragCoord.xy), last = textureSize(uFound, 0) - 1;
  vec4 here = texelFetch(uFound, at, 0);
  float open = here.x, total = 1.0;
  float wide = here.z < 6.0 ? 2.5 : here.z < 20.0 ? 1.5 : 1.0;
  for (int k = 0; k < 12; k++) {
    float turn = 2.39996 * float(k), far = sqrt(float(k) + 0.6) * wide;
    vec2 o = round(vec2(cos(turn), sin(turn)) * far);
    ivec2 q = clamp(at + ivec2(o), ivec2(0), last);
    vec4 t = texelFetch(uFound, q, 0);
    float share = max(1.0 - abs(t.y / here.y - 1.0) / (0.004 + 1.5 * here.w * length(o)), 0.0);
    open += t.x * share;
    total += share;
  }
  outOpen = vec4(open / total, here.y, 0.0, 0.0);
}`, ["uFound"]),
  };

  // Shaders that call ambientOpen()
  const readers = [program, ...plantPrograms].map((p) => {
    gl.useProgram(p);
    gl.uniform1i(gl.getUniformLocation(p, "uOpen"), UNIT);
    return { p, view: gl.getUniformLocation(p, "uOpenView"), moved: gl.getUniformLocation(p, "uOpenMoved"), depth: gl.getUniformLocation(p, "uOpenDepth") };
  });

  let width = 0, height = 0, skip = 0, depths = null, turns = [], result = null;
  const drop = () => {
    if (!depths) return;
    gl.deleteTexture(depths.tex);
    for (const f of depths.frames) gl.deleteFramebuffer(f);
    for (const t of [...turns, result]) frame.drop(t);
  };
  const resize = (ctx) => {
    const wanted = QUALITY === 2 && ctx.width * ctx.height < 3e6 ? 1 : 2;
    if (width === ctx.width && height === ctx.height && skip === wanted) return;
    drop();
    [width, height, skip] = [ctx.width, ctx.height, wanted];
    const [w, h] = [Math.ceil(width / skip), Math.ceil(height / skip)];
    const levels = Math.min(LEVELS, Math.floor(Math.log2(Math.max(w, h))) + 1);
    const tex = gl.createTexture();
    gl.activeTexture(gl.TEXTURE15);
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texStorage2D(gl.TEXTURE_2D, levels, gl.R32F, w, h);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST_MIPMAP_NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    depths = { tex, frames: [], width: w, height: h };
    for (let level = 0; level < levels; level++) {
      depths.frames.push(gl.createFramebuffer());
      gl.bindFramebuffer(gl.FRAMEBUFFER, depths.frames[level]);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, level);
    }
    turns = [frame.target(w, h, gl.RGBA16F), frame.target(w, h, gl.RGBA16F)];
    result = frame.target(w, h, gl.RG16F);
    past = null;
  };

  let past = null, count = 0;
  const moved = (cam) => (past ? [0, 1, 2].map((k) => cam.camPos[k] - past.camPos[k]) : [0, 0, 0]);
  const real = Boolean(gl.getExtension("EXT_color_buffer_float"));
  const self = { on: true };
  const works = (natural) => self.on && real && QUALITY > 0 && natural === 1;

  // Hands the result of the last picture to the shaders that are about to draw this one
  frame.add("shadow", 90, ({ cam, natural }) => {
    if (!works(natural)) past = null;
    for (const { p, view, moved: way, depth } of readers) {
      gl.useProgram(p);
      gl.uniform4f(way, ...moved(cam), past ? 1 : 0);
      if (!past) continue;
      gl.uniformMatrix4fv(view, false, past.view);
      gl.uniform1f(depth, past.depth);
    }
    gl.activeTexture(gl.TEXTURE0 + UNIT);
    gl.bindTexture(gl.TEXTURE_2D, past ? result.tex : null);
  });

  frame.add("opaque", 10, (ctx) => {
    if (!works(ctx.natural)) return;
    resize(ctx);
    const { inverse, coarser, search, smooth } = own;
    const metre = 1 / (state.params.planet.radius_km * 1000);

    frame.use(inverse, { ...depths, frame: depths.frames[0] });
    gl.uniform1i(inverse.loc.uSkip, skip);
    gl.uniform1f(inverse.loc.uMetre, metre);
    frame.draw();
    for (let level = 1; level < depths.frames.length; level++) {
      frame.use(coarser, { frame: depths.frames[level], width: Math.max(1, depths.width >> level), height: Math.max(1, depths.height >> level) });
      frame.bind(10, coarser.loc.uFiner, depths.tex);
      // A level is only written while the finer one is read.
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_BASE_LEVEL, level - 1);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAX_LEVEL, level - 1);
      gl.uniform2i(coarser.loc.uLast, Math.max(1, depths.width >> (level - 1)) - 1, Math.max(1, depths.height >> (level - 1)) - 1);
      frame.draw();
    }
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_BASE_LEVEL, 0);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAX_LEVEL, depths.frames.length - 1);

    const [into, from] = [turns[count & 1], turns[(count + 1) & 1]];
    const way = moved(ctx.cam);
    // Standing still, more pictures are averaged: nothing is left to flicker.
    const still = past && past.view.every((v, i) => v === ctx.steady[i]) && way.every((v) => v === 0);
    frame.use(search, into);
    frame.bind(10, search.loc.uInverse, depths.tex);
    frame.bind(11, search.loc.uPast, from.tex);
    gl.uniformMatrix4fv(search.loc.uPastView, false, past ? past.view : ctx.steady);
    gl.uniform4f(search.loc.uMoved, ...way, past ? 1 : 0);
    // A depth of 24 bits tells 1/z to within 2^-24 of 1/near.
    gl.uniform4f(search.loc.uScale, metre, DEPTH_UNIT, (metre / ctx.near) * 2 ** -24, skip);
    gl.uniform2f(search.loc.uFull, width, height);
    gl.uniform3i(search.loc.uTries, QUALITY === 2 ? 2 : 1, QUALITY === 2 ? 8 : 6, count);
    gl.uniform1f(search.loc.uMost, still ? 64 : 16);
    frame.draw();

    frame.use(smooth, result);
    frame.bind(10, smooth.loc.uFound, into.tex);
    frame.draw();

    past = { camPos: [...ctx.cam.camPos], view: ctx.steady, depth: DEPTH_UNIT / metre };
    count++;
  });
  return self;
})();
