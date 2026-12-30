// WorldForge — from the scene to the picture: the planet is drawn in linear colors with its depth, effects are
// laid over it, and the last passes develop the whole like a camera would.
//
// Each effect registers with `frame.add(stage, order, run)`, lower orders first:
// - "shadow": before anything is drawn (shadow maps...);
// - "opaque": ground, plants & cutaway are drawn, not the water. Their depth can be read; what is drawn goes over them;
// - "post": everything is drawn. `run` reads `ctx.color`, draws into `ctx.next()`, which becomes `ctx.color`.
// `ctx` holds { cam, aspect, drawList, reliefExag, viewProjRot, steady, shift, near, far, tan, width, height, natural, color, depth }.
// The view shakes by a fraction of a pixel from one picture to the next, which smooths edges over time: `viewProjRot`
// is what the scene is drawn with, `steady` the same without the shake, to find where a point was a moment ago.

// ---------------- Quality ----------------
// 2 on good graphics cards, 1 on modest ones, 0 for the bare minimum. Effects read it for each picture.
let QUALITY = 2;

const quality = (() => {
  const info = gl.getExtension("WEBGL_debug_renderer_info");
  const card = String(info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER));
  const level = /swiftshader|llvmpipe|basic render/i.test(card) ? 0 : /intel|mali|adreno|radeon\(tm\) graphics/i.test(card) ? 1 : 2;
  const LEVELS = { auto: level, high: 2, medium: 1, low: 0 };
  const SCALES = [1, 0.85, 0.7, 0.58]; // of the picture in automatic mode, from fast cards to slow ones
  const SLOW_MS = 25, FAST_MS = 19, WATCHED = 45;
  const select = document.getElementById("qualitySelect");
  let step, times, before, idle, patience, calm, last = 0;

  const self = {
    choice: "auto",
    scale: 1, // of the scene of the physical map, compared with the page
    choose(choice) {
      self.choice = choice in LEVELS ? choice : "auto";
      QUALITY = LEVELS[self.choice];
      self.scale = self.choice === "low" ? 0.75 : 1;
      [step, times, before, idle, patience, calm] = [0, [], 0, 0, 4, 0];
      select.value = self.choice;
    },
    // Keeps an eye on the time each picture takes, in automatic mode: below 40 a second, the scene gets smaller.
    watch() {
      const now = performance.now(), took = now - last;
      last = now;
      // Tiles being worked out slow everything down for a moment, and a hidden page stands still.
      if (self.choice !== "auto" || state.pendingQueue.length || state.inFlight || took > 400) {
        times = [];
        return;
      }
      times.push(took);
      if (times.length < WATCHED) return;
      const usual = times.sort((a, b) => a - b)[WATCHED >> 1];
      times = [];
      if (before && usual > before * 0.93) {
        // It did not help: something else is slow, and there is no point in a coarse picture.
        [step, before, idle] = [step - 1, 0, patience * 10];
      } else {
        before = 0;
        calm = usual < FAST_MS ? calm + 1 : 0;
        if (idle > 0) idle--;
        // Each time it turns out too much for the card, going back up waits twice as long.
        else if (usual > SLOW_MS && step < SCALES.length - 1) [step, before, patience] = [step + 1, usual, patience * 2];
        else if (step > 0 && calm >= patience) [step, calm] = [step - 1, 0];
      }
      self.scale = SCALES[step];
    },
  };
  let saved = null;
  try { saved = localStorage.getItem("worldforge-quality"); } catch { /* private browsing */ }
  self.choose(saved);
  select.addEventListener("change", () => {
    self.choose(select.value);
    try { localStorage.setItem("worldforge-quality", self.choice); } catch { /* private browsing */ }
  });
  return self;
})();

const FULLSCREEN_VS = `#version 300 es
out vec2 vUV;
void main() {
  vec2 p = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 4.0 - 1.0;
  vUV = p * 0.5 + 0.5;
  gl_Position = vec4(p, 0.0, 1.0);
}`;

// Where the ground of a pixel is, from its depth. Positions are relative to the camera, in radii of the planet.
const DEPTH_GLSL = `
uniform highp sampler2D uDepth;
uniform vec4 uLens; // half-width & half-height of the view at a distance of 1, near & far planes
uniform vec2 uShift; // of this picture: from -1 to 1 across the view
uniform vec3 uRight, uTop, uForward, uCamPos;
bool isSky(float d) { return d >= 1.0; }
// Written so that nothing is lost to rounding: far away, d is within a hair of 1.
float alongView(float d) { return uLens.z / ((1.0 - d) + d * uLens.z / uLens.w); }
vec3 rayAt(vec2 uv) { vec2 p = (uv * 2.0 - 1.0 - uShift) * uLens.xy; return uForward + uRight * p.x + uTop * p.y; } // 1 deep, not of length 1
vec3 placeAt(vec2 uv, float d) { return rayAt(uv) * alongView(d); }
`;

const frame = (() => {
  const hooks = { shadow: [], opaque: [], post: [] };
  const vao = gl.createVertexArray();
  const real = Boolean(gl.getExtension("EXT_color_buffer_float") || gl.getExtension("EXT_color_buffer_half_float"));
  const inner = real ? gl.RGBA16F : gl.RGBA8;
  gl.getExtension("OES_texture_float_linear");
  let width = 0, height = 0, scene = null, opaque = null, spares = [], ctx = null, samples = -1, shakes = 0;

  const texture = (w, h, format, filter = gl.LINEAR) => {
    const tex = gl.createTexture();
    gl.activeTexture(gl.TEXTURE15);
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texStorage2D(gl.TEXTURE_2D, 1, format, w, h);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return tex;
  };
  // Something to draw into: { frame, tex, depth, width, height }
  const target = (w, h, format = inner, withDepth = false) => {
    const t = { frame: gl.createFramebuffer(), tex: format ? texture(w, h, format) : null, depth: withDepth ? texture(w, h, gl.DEPTH_COMPONENT24, gl.NEAREST) : null, width: w, height: h };
    gl.bindFramebuffer(gl.FRAMEBUFFER, t.frame);
    if (t.tex) gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t.tex, 0);
    else gl.drawBuffers([gl.NONE]);
    if (t.depth) gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, t.depth, 0);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    return t;
  };
  const drop = (t) => {
    if (!t) return;
    for (const tex of [t.tex, t.depth]) if (tex) gl.deleteTexture(tex);
    for (const b of t.buffers || []) gl.deleteRenderbuffer(b);
    gl.deleteFramebuffer(t.frame);
  };

  // Several samples per pixel, brought down to one by `gather`
  const most = Math.min(gl.getParameter(gl.MAX_SAMPLES), gl.getInternalformatParameter(gl.RENDERBUFFER, inner, gl.SAMPLES)[0] || 0);
  const resize = (scale) => {
    const w = Math.max(1, Math.round(canvas.width * scale)), h = Math.max(1, Math.round(canvas.height * scale));
    const wanted = Math.min(most, QUALITY === 2 && w * h < 6e6 ? 4 : QUALITY > 0 ? 2 : 0);
    if (width === w && height === h && samples === wanted) return;
    [width, height, samples] = [w, h, wanted];
    for (const t of [scene, opaque, ...spares]) drop(t);
    scene = { frame: gl.createFramebuffer(), buffers: [gl.createRenderbuffer(), gl.createRenderbuffer()] };
    gl.bindFramebuffer(gl.FRAMEBUFFER, scene.frame);
    [[inner, gl.COLOR_ATTACHMENT0], [gl.DEPTH_COMPONENT24, gl.DEPTH_ATTACHMENT]].forEach(([format, at], i) => {
      gl.bindRenderbuffer(gl.RENDERBUFFER, scene.buffers[i]);
      gl.renderbufferStorageMultisample(gl.RENDERBUFFER, samples, format, width, height);
      gl.framebufferRenderbuffer(gl.FRAMEBUFFER, at, gl.RENDERBUFFER, scene.buffers[i]);
    });
    // Effects may read the depth: none draws into the target that carries it.
    [opaque, spares] = [target(width, height, inner, true), [target(width, height), target(width, height)]];
  };
  // Evenly spread numbers between 0 & 1
  const halton = (n, base) => {
    let sum = 0;
    for (let part = 1 / base; n > 0; n = Math.floor(n / base), part /= base) sum += (n % base) * part;
    return sum;
  };
  const gather = () => {
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, scene.frame);
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, opaque.frame);
    gl.blitFramebuffer(0, 0, width, height, 0, 0, width, height, gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT, gl.NEAREST);
    gl.bindFramebuffer(gl.FRAMEBUFFER, scene.frame);
  };
  const run = (stage) => {
    if (!hooks[stage].length) return;
    gl.disable(gl.CULL_FACE);
    for (const h of hooks[stage]) h.run(ctx);
    gl.enable(gl.CULL_FACE);
    gl.disable(gl.BLEND);
    gl.activeTexture(gl.TEXTURE0);
  };

  const self = {
    texture, target, drop, format: inner, real,
    add(stage, order, run) {
      hooks[stage].push({ order, run });
      hooks[stage].sort((a, b) => a.order - b.order);
    },
    // A program that covers the screen: `names` are its uniforms, besides those of DEPTH_GLSL
    pass: (fs, names = []) => linkProgram(FULLSCREEN_VS, fs, ["uDepth", "uLens", "uShift", "uRight", "uTop", "uForward", "uCamPos", ...names]),
    // Starts such a program. Texture unit 9 holds the depth; those below belong to the ground, effects use 10 to 15.
    use({ program, loc }, into) {
      gl.useProgram(program);
      gl.bindFramebuffer(gl.FRAMEBUFFER, into ? into.frame : null);
      gl.viewport(0, 0, into?.width ?? canvas.width, into?.height ?? canvas.height);
      gl.disable(gl.DEPTH_TEST);
      if (loc.uDepth) self.bind(9, loc.uDepth, ctx.depth);
      gl.uniform4f(loc.uLens, ...ctx.tan, ctx.near, ctx.far);
      gl.uniform2f(loc.uShift, ...ctx.shift);
      gl.uniform3f(loc.uRight, ...ctx.cam.camRight);
      gl.uniform3f(loc.uTop, ...ctx.cam.camUp);
      gl.uniform3f(loc.uForward, ...ctx.cam.camFwd);
      gl.uniform3f(loc.uCamPos, ...ctx.cam.camPos);
    },
    bind(unit, at, tex, kind = gl.TEXTURE_2D) {
      gl.activeTexture(gl.TEXTURE0 + unit);
      gl.bindTexture(kind, tex);
      gl.uniform1i(at, unit);
    },
    draw() {
      gl.bindVertexArray(vao);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      gl.enable(gl.DEPTH_TEST);
    },

    begin(made) {
      quality.watch();
      // Other maps are drawn as they are: their colors & limits have a meaning.
      const filmed = real && made.natural === 1;
      resize(filmed ? quality.scale : 1);
      shakes = (shakes + 1) % 16;
      const shift = filmed ? [(2 * halton(shakes + 1, 2) - 1) / width, (2 * halton(shakes + 1, 3) - 1) / height] : [0, 0];
      ctx = { ...made, filmed, shift, steady: made.viewProjRot.slice(), width, height, scene, color: null, depth: null };
      for (let c = 0; c < 16; c += 4) for (let r = 0; r < 2; r++) made.viewProjRot[c + r] += shift[r] * made.viewProjRot[c + 3];
      run("shadow");
      gl.bindFramebuffer(gl.FRAMEBUFFER, scene.frame);
      gl.viewport(0, 0, width, height);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      gl.enable(gl.DEPTH_TEST);
      gl.enable(gl.CULL_FACE);
    },
    // Ground & plants are drawn.
    solid() {
      if (!hooks.opaque.length) return;
      gather();
      [ctx.color, ctx.depth] = [opaque.tex, opaque.depth];
      run("opaque");
      gl.bindFramebuffer(gl.FRAMEBUFFER, scene.frame);
      gl.viewport(0, 0, width, height);
    },
    end() {
      gather();
      let [into, other] = spares;
      [ctx.color, ctx.depth] = [opaque.tex, opaque.depth];
      gl.disable(gl.CULL_FACE);
      for (const h of hooks.post) {
        // An effect with nothing to do never asks for it, and leaves the picture as it is.
        let asked = false;
        ctx.next = () => ((asked = true), into);
        h.run(ctx);
        if (!asked) continue;
        ctx.color = into.tex;
        [into, other] = [other, into];
      }
      ctx.next = () => into;
      camera.shoot(ctx);
      gl.enable(gl.CULL_FACE);
      gl.activeTexture(gl.TEXTURE0);
    },
  };
  return self;
})();

// ---------------- Camera ----------------
// What follows the scene, for the physical map: pictures are gathered over time, a little light spreads in the
// lens, the exposure follows the light of the middle of the view, and the film keeps the hue of bright things.
const camera = (() => {
  // Light on the way to the film: "uBright" is how much of it the exposure lets through.
  const TONE = `
  float luma(vec3 c) { return dot(c, vec3(0.2126, 0.7152, 0.0722)); }
  float most(vec3 c) { return max(c.r, max(c.g, c.b)); }
  // Bright pixels weigh less, or the edges of what shines would be jagged & sparks would leave squares.
  vec4 tame(vec4 c, float bright) { return c / (1.0 + bright * most(c.rgb)); }
  vec4 untame(vec4 c, float bright) { return c / max(1.0 - bright * most(c.rgb), 1e-4); }`;

  // Each picture is drawn a fraction of a pixel aside from the last one. Added up where the ground was
  // a moment ago, they make a picture with many samples per pixel. What was elsewhere, hidden or of another color
  // then is brought back among the colors around the pixel now, so that nothing drags a ghost.
  const gathering = frame.pass(`#version 300 es
precision highp float;
in vec2 vUV;
uniform sampler2D uColor, uPast, uExposure;
uniform mat4 uBefore; // the view of the last picture
uniform vec3 uMoved; // how far the camera has come since
uniform float uFresh; // least share of the new picture
out vec4 outColor;
${DEPTH_GLSL}${TONE}
vec3 split(vec3 c) { return vec3(dot(c, vec3(0.25, 0.5, 0.25)), 0.5 * (c.r - c.b), dot(c, vec3(-0.25, 0.5, -0.25))); }
vec3 unsplit(vec3 c) { return vec3(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z); }
// Bicubic: a plain average of four pixels would blur a bit more at each step.
vec4 past(vec2 at, vec2 size) {
  vec2 mid = floor(at - 0.5) + 0.5, f = at - mid;
  vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f)), w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
  vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f)), w3 = f * f * (-0.5 + 0.5 * f);
  vec2 w12 = w1 + w2, p0 = (mid - 1.0) / size, p3 = (mid + 2.0) / size, p12 = (mid + w2 / w12) / size;
  vec4 sum = texture(uPast, vec2(p12.x, p0.y)) * w12.x * w0.y + texture(uPast, vec2(p0.x, p12.y)) * w0.x * w12.y
    + texture(uPast, p12) * w12.x * w12.y + texture(uPast, vec2(p3.x, p12.y)) * w3.x * w12.y + texture(uPast, vec2(p12.x, p3.y)) * w12.x * w3.y;
  return sum / (w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y);
}
void main() {
  vec2 size = vec2(textureSize(uColor, 0));
  ivec2 here = ivec2(gl_FragCoord.xy), last = ivec2(size) - 1;
  float bright = exp2(texelFetch(uExposure, ivec2(0), 0).r);
  vec4 sum = vec4(0.0);
  vec3 mean = vec3(0.0), spread = vec3(0.0), dimmest = vec3(1e9), brightest = vec3(0.0);
  float total = 0.0, nearest = 1.0, thin = 1.0, full = 0.0;
  for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
    ivec2 at = clamp(here + ivec2(x, y), ivec2(0), last);
    vec4 c = texelFetch(uColor, at, 0);
    if (!(most(abs(c.rgb)) < 6e4)) c = vec4(0.0, 0.0, 0.0, 1.0); // what a shader got wrong would stay for ever
    c.a = min(c.a, 1.0); // leaves drawn over one another add up
    c = tame(max(c, 0.0), bright);
    vec2 away = vec2(x, y) - 0.5 * uShift * size;
    float w = exp(-2.6 * dot(away, away));
    sum += c * w;
    total += w;
    vec3 s = split(c.rgb);
    mean += s;
    spread += s * s;
    dimmest = min(dimmest, c.rgb);
    brightest = max(brightest, c.rgb);
    thin = min(thin, c.a);
    full = max(full, c.a);
    // The edge of a near thing moves along with it.
    nearest = min(nearest, texelFetch(uDepth, at, 0).r);
  }
  vec4 now = sum / total;
  mean /= 9.0;
  spread = sqrt(max(spread / 9.0 - mean * mean, 0.0));

  vec3 ray = rayAt(vUV + 0.5 * uShift);
  vec4 was = uBefore * (isSky(nearest) ? vec4(ray, 0.0) : vec4(ray * alongView(nearest) + uMoved, 1.0));
  vec2 from = 0.5 + 0.5 * was.xy / was.w;
  float moved = length((from - vUV) * size);
  if (moved < 0.02) from = vUV;
  vec4 old = moved < 0.02 ? texelFetch(uPast, here, 0) : max(past(from * size, size), 0.0);
  old = tame(old, bright);
  old.rgb = clamp(old.rgb, dimmest, brightest); // the bicubic draws dark rings around sparks
  // Brought back towards the middle of the colors around
  float slack = mix(1.6, 1.0, smoothstep(0.0, 1.5, moved));
  vec3 gap = split(old.rgb) - mean, room = slack * spread + 1e-5;
  vec3 over = abs(gap) / room;
  old.rgb = unsplit(mean + gap / max(most(over), 1.0));
  old.a = clamp(old.a, thin, full);

  bool seen = was.w > 0.0 && all(greaterThan(from, vec2(0.0))) && all(lessThan(from, vec2(1.0)));
  float share = seen ? max(uFresh, mix(0.06, 0.12, smoothstep(0.0, 2.0, moved))) : 1.0;
  outColor = max(untame(mix(old, now, share), bright), 0.0);
}`, ["uColor", "uPast", "uExposure", "uBefore", "uMoved", "uFresh"]);

  // Leaves that brush against the lens are blurred, and what lies behind a little when one looks at them: a lens
  // 7 mm wide, so that nothing further than a few meters is ever out of focus in a landscape.
  const focusing = frame.pass(`#version 300 es
precision highp float;
in vec2 vUV;
uniform sampler2D uColor, uExposure;
uniform float uMetres; // in a radius of the planet
out vec4 outColor;
${DEPTH_GLSL}
float focus, scale, widest;
// Radius of the spot that a point becomes on the picture, in pixels
float blur(float depth) { return min(0.0035 * abs(1.0 / (alongView(min(depth, 0.9999999)) * uMetres) - focus) * scale, widest); }
void main() {
  vec2 size = vec2(textureSize(uColor, 0));
  focus = texelFetch(uExposure, ivec2(0), 0).g;
  scale = 0.5 * size.y / uLens.y;
  widest = 9.0 * size.y / 900.0;
  float depth = texture(uDepth, vUV).r, own = blur(depth);
  vec4 sum = texture(uColor, vUV);
  float total = 1.0;
  for (int k = 0; k < 40; k++) {
    float r = widest * sqrt((float(k) + 0.5) / 40.0), a = 2.39996 * float(k);
    vec2 at = vUV + r * vec2(cos(a), sin(a)) / size;
    float d = texture(uDepth, at).r, b = blur(d);
    // What lies behind never spreads over what is sharp before it.
    if (d > depth) b = min(b, own);
    float w = clamp(b - r + 0.5, 0.0, 1.0);
    sum += texture(uColor, at) * w;
    total += w;
  }
  outColor = sum / total;
}`, ["uColor", "uExposure", "uMetres"]);

  // Smaller & smaller pictures, which hold the light that spreads in the lens & tell how bright the view is
  const shrink = frame.pass(`#version 300 es
precision highp float;
in vec2 vUV;
uniform sampler2D uColor;
uniform float uFirst;
out vec4 outColor;
${TONE}
void main() {
  vec2 e = 1.0 / vec2(textureSize(uColor, 0));
  vec4 box[5] = vec4[5](vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0));
  for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
    vec4 c = texture(uColor, vUV + 2.0 * vec2(x, y) * e);
    if (x <= 0 && y <= 0) box[0] += c;
    if (x >= 0 && y <= 0) box[1] += c;
    if (x <= 0 && y >= 0) box[2] += c;
    if (x >= 0 && y >= 0) box[3] += c;
  }
  for (int k = 0; k < 4; k++) box[4] += texture(uColor, vUV + vec2(k & 1, k >> 1) * 2.0 * e - e);
  // A single bright pixel must not blink in the halo as it goes from one square to the next.
  float total = 0.0;
  outColor = vec4(0.0);
  for (int k = 0; k < 5; k++) {
    vec4 c = 0.25 * box[k];
    float w = (k < 4 ? 0.125 : 0.5) / (1.0 + uFirst * most(c.rgb));
    outColor += c * w;
    total += w;
  }
  outColor /= total;
}`, ["uColor", "uFirst"]);
  const spreading = frame.pass(`#version 300 es
precision highp float;
in vec2 vUV;
uniform sampler2D uColor, uWide;
out vec4 outColor;
void main() {
  vec2 e = 1.0 / vec2(textureSize(uWide, 0));
  vec4 wide = 4.0 * texture(uWide, vUV);
  for (int k = 0; k < 4; k++) {
    float a = float(k & 1) * 2.0 - 1.0, b = float(k >> 1) * 2.0 - 1.0;
    wide += texture(uWide, vUV + vec2(a, b) * e) + 2.0 * texture(uWide, vUV + (k < 2 ? vec2(a, 0.0) : vec2(0.0, a)) * e);
  }
  outColor = mix(texture(uColor, vUV), wide / 16.0, 0.64);
}`, ["uColor", "uWide"]);

  // Exposure, in stops, and what the lens is focused on. The exposure is halfway between that of a camera, which
  // turns snow & coal into the same gray, and that of the eye.
  const metering = frame.pass(`#version 300 es
precision highp float;
uniform sampler2D uColor, uExposure;
uniform float uPace; // share of the way done in this picture
uniform float uMetres;
uniform float uEye; // 1 on the ground; from space, the planet is taken in full sun whatever is in sight
out vec4 outColor;
${DEPTH_GLSL}${TONE}
void main() {
  ivec2 size = textureSize(uColor, 0);
  float total = 1e-4, stops = 0.0, peak = 0.0;
  for (int y = 0; y < size.y; y++) for (int x = 0; x < size.x; x++) {
    vec4 c = texelFetch(uColor, ivec2(x, y), 0);
    vec2 p = (vec2(x, y) + 0.5) / vec2(size) * 2.0 - 1.0;
    // The middle, a little below: the sky must not turn the ground black.
    float w = c.a * exp(-1.3 * dot(p, p) - 0.7 * p.y);
    float light = clamp(luma(c.rgb) / max(c.a, 0.02), 0.002, 6.0);
    stops += w * log2(light);
    peak += w * pow(light, 4.0);
    total += w;
  }
  float usual = stops / total, wanted = LOG_GRAY - usual;
  wanted = 0.25 + (wanted > 0.0 ? 0.42 : 0.30) * uEye * wanted;
  // Snow in the sun keeps its relief, even in a dark landscape.
  wanted = min(wanted, log2(1.8) - 0.25 * log2(peak / total + 1e-6));
  wanted = total > 0.01 ? clamp(wanted, -2.0, 1.8) : 0.0;
  // Sharp where one looks: the inverse of the distance of the middle, in meters
  float focus = 0.0;
  for (int k = 0; k < 64; k++) focus += 1.0 / (alongView(min(texture(uDepth, vec2(0.36, 0.30) + vec2(k & 7, k >> 3) * vec2(0.04, 0.05)).r, 0.9999999)) * uMetres);
  outColor = vec4(mix(texelFetch(uExposure, ivec2(0), 0).rg, vec2(wanted, focus / 64.0), uPace), 0.0, 1.0);
}`.replace("LOG_GRAY", Math.log2(0.18).toFixed(4)), ["uColor", "uExposure", "uPace", "uMetres", "uEye"]);

  const developing = frame.pass(`#version 300 es
precision highp float;
in vec2 vUV;
uniform sampler2D uColor, uHalo, uExposure;
uniform vec4 uLens;
uniform float uTime;
out vec4 outColor;
${LIGHT_GLSL}${TONE}
// Colors are first brought closer to gray, all the more as they are bright, then taken apart again: a strong light
// turns white instead of sliding to pure red, yellow or cyan.
const mat3 INTO_FILM = mat3(0.84248, 0.04233, 0.04238, 0.07843, 0.87847, 0.07843, 0.07922, 0.07917, 0.87914);
const mat3 OUT_OF_FILM = mat3(1.19688, -0.05290, -0.05297, -0.09802, 1.15190, -0.09804, -0.09903, -0.09896, 1.15107);
vec3 exposeFilm(vec3 light) {
  vec3 x = pow(max(INTO_FILM * light, 0.0), vec3(1.3));
  vec3 y = max(OUT_OF_FILM * (x / (x + 0.43)), 0.0);
  return clamp(y, 0.0, 1.0);
}
float grainAt(vec2 at) { return fract(52.9829189 * fract(dot(at, vec2(0.06711056, 0.00583715)))); }
void main() {
  float bright = exp2(texelFetch(uExposure, ivec2(0), 0).r);
  vec2 e = 1.0 / vec2(textureSize(uColor, 0));
  vec4 c = tame(texture(uColor, vUV), bright);
  vec4 n = tame(texture(uColor, vUV + vec2(0.0, e.y)), bright), s = tame(texture(uColor, vUV - vec2(0.0, e.y)), bright);
  vec4 a = tame(texture(uColor, vUV + vec2(e.x, 0.0)), bright), b = tame(texture(uColor, vUV - vec2(e.x, 0.0)), bright);
  // Sharper, as far as it goes without a dark or bright line along the edges
  float low = min(luma(c.rgb), min(min(luma(n.rgb), luma(s.rgb)), min(luma(a.rgb), luma(b.rgb))));
  float high = max(luma(c.rgb), max(max(luma(n.rgb), luma(s.rgb)), max(luma(a.rgb), luma(b.rgb))));
  float edge = 0.16 * sqrt(clamp(min(low, 1.0 - high) / max(high, 1e-4), 0.0, 1.0));
  c = max((c - edge * (n + s + a + b)) / (1.0 - 4.0 * edge), 0.0);
  c = untame(c, bright);

  vec2 p = (vUV * 2.0 - 1.0) * uLens.xy;
  float corner = pow(1.0 + dot(p, p), -0.35); // less light reaches the corners
  vec3 light = mix(c.rgb, texture(uHalo, vUV).rgb, 0.05) * bright * corner;
  // Where the page shows behind, only the halo hides it a little.
  float share = max(clamp(c.a, 0.0, 1.0), 1.0 - exp(-most(light)));
  vec3 color = toDisplay(exposeFilm(light / max(share, 1e-3)));
  // Grain, finest in the light. It also hides the steps of slow changes of color.
  vec2 at = gl_FragCoord.xy + 5.588238 * floor(mod(uTime * 24.0, 64.0));
  float grain = grainAt(at) + grainAt(at + vec2(47.0, 17.0)) - 1.0;
  color += grain * (0.6 + 2.2 * (1.0 - luma(color))) / 255.0;
  outColor = vec4(clamp(color, 0.0, 1.0) * share, share);
}`, ["uColor", "uHalo", "uExposure", "uTime"]);

  // Maps, whose colors have a meaning, come out as they were painted.
  const copying = frame.pass(`#version 300 es
precision highp float;
in vec2 vUV;
uniform sampler2D uColor;
out vec4 outColor;
${LIGHT_GLSL}
void main() {
  vec4 c = texture(uColor, vUV);
  float share = clamp(c.a, 0.0, 1.0);
  outColor = vec4(clamp(toDisplay(film(max(c.rgb, 0.0) / max(share, 1e-3))), 0.0, 1.0) * share, share);
}`, ["uColor"]);

  const LEVELS = 6;
  const meters = [frame.target(1, 1), frame.target(1, 1)];
  let width = 0, height = 0, pasts = [], small = [], wide = [];
  let age = 0, before = null; // pictures gathered so far & the view of the last one

  const resize = (w, h) => {
    if (width === w && height === h) return;
    for (const t of [...pasts, ...small, ...wide]) frame.drop(t);
    [width, height, age, small, wide] = [w, h, 0, [], []];
    pasts = [frame.target(w, h), frame.target(w, h)];
    for (let k = 1; k <= LEVELS; k++) {
      const size = [Math.max(1, w >> k), Math.max(1, h >> k)];
      small.push(frame.target(...size));
      if (k < LEVELS) wide.push(frame.target(...size));
    }
  };

  return {
    shoot(ctx) {
      if (!ctx.filmed) {
        before = null;
        frame.use(copying, null);
        frame.bind(10, copying.loc.uColor, ctx.color);
        frame.draw();
        return;
      }
      resize(ctx.width, ctx.height);
      // Somewhere else all at once: nothing of the last picture is of use.
      const { camPos } = ctx.cam, now = performance.now();
      const moved = before ? camPos.map((x, k) => x - before.camPos[k]) : [0, 0, 0];
      const cut = !before || Math.hypot(...moved) > 2 * Math.max(state.altitude, before.altitude);
      if (cut) age = 0;

      let at = gathering.loc;
      frame.use(gathering, pasts[0]);
      frame.bind(10, at.uColor, ctx.color);
      frame.bind(11, at.uPast, pasts[1].tex);
      frame.bind(12, at.uExposure, meters[1].tex);
      gl.uniformMatrix4fv(at.uBefore, false, before ? before.steady : ctx.steady);
      gl.uniform3f(at.uMoved, ...moved);
      gl.uniform1f(at.uFresh, 1 / ++age);
      frame.draw();
      let picture = pasts[0].tex;
      pasts.reverse();

      const metres = state.params.planet.radius_km * 1000;
      if (QUALITY === 2 && state.altitude * metres < 120) {
        at = focusing.loc;
        const through = ctx.next();
        frame.use(focusing, through);
        frame.bind(10, at.uColor, picture);
        frame.bind(11, at.uExposure, meters[1].tex);
        gl.uniform1f(at.uMetres, metres);
        frame.draw();
        picture = through.tex;
      }

      at = shrink.loc;
      small.forEach((into, k) => {
        frame.use(shrink, into);
        frame.bind(10, at.uColor, k ? small[k - 1].tex : picture);
        gl.uniform1f(at.uFirst, k ? 0 : 1);
        frame.draw();
      });

      at = metering.loc;
      frame.use(metering, meters[0]);
      frame.bind(10, at.uColor, (small.find((t) => t.height <= 32) ?? small[LEVELS - 1]).tex);
      frame.bind(11, at.uExposure, meters[1].tex);
      gl.uniform1f(at.uMetres, metres);
      gl.uniform1f(at.uEye, 1 - 0.85 * Math.max(0, Math.min(1, (state.altitude - 0.01) / 0.15)));
      gl.uniform1f(at.uPace, cut ? 1 : 1 - Math.exp(-Math.min(now - before.at, 200) / 1100));
      frame.draw();
      meters.reverse();

      at = spreading.loc;
      for (let k = LEVELS - 2; k >= 0; k--) {
        frame.use(spreading, wide[k]);
        frame.bind(10, at.uColor, small[k].tex);
        frame.bind(11, at.uWide, (wide[k + 1] ?? small[k + 1]).tex);
        frame.draw();
      }

      at = developing.loc;
      frame.use(developing, null);
      frame.bind(10, at.uColor, picture);
      frame.bind(11, at.uHalo, wide[0].tex);
      frame.bind(12, at.uExposure, meters[1].tex);
      gl.uniform1f(at.uTime, ctx.time % 1000);
      frame.draw();
      before = { camPos, steady: ctx.steady, altitude: state.altitude, at: now };
    },
  };
})();
