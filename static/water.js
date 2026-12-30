// WorldForge — water: the sea, lakes & rivers, drawn over the ground once it is there to be seen through them.
//
// What lies below is read from the picture of the ground (frame.solid): it is bent by the surface, dimmed by
// the depth of the water color after color, and lost in the light that the water itself scatters. The surface
// sends back the relief (a ray followed on the screen), the sky where there is none, and the glitter of the sun.
// Lakes & rivers are painted on the ground by the server: a second pass lays water over their blue.

const WATER_VS = `#version 300 es
precision highp float;
precision highp sampler2DArray;

layout(location = 0) in vec2 aGridUV;
layout(location = 2) in vec3 aRelief; // height, d(height)/du, d(height)/dv

uniform mat4 uViewProjRot;
uniform vec3 uCenter, uFromCam;
uniform int uFace;
uniform vec2 uOrigin, uDetail;
uniform float uStep, uReliefScale, uFresh, uCellM, uMetres;
uniform vec3 uMatScale;
uniform float uSwash; // highest ground that waves run over (m)
uniform float uSwellM; // metres of height for a unit of the pattern of the swell
uniform sampler2DArray uWaves;

out vec2 vUV, vDetail;
out vec3 vDir, vRel, vAlongU, vAlongV;
out float vHeight;
out vec2 vRise; // slope of the ground as it is drawn, along vAlongU & vAlongV

vec3 axisU(int face) {
  if (face == 0) return vec3(0.0, 0.0, -1.0);
  if (face == 1) return vec3(0.0, 0.0, 1.0);
  return vec3(face == 5 ? -1.0 : 1.0, 0.0, 0.0);
}
vec3 axisV(int face) {
  if (face == 2) return vec3(0.0, 0.0, -1.0);
  if (face == 3) return vec3(0.0, 0.0, 1.0);
  return vec3(0.0, 1.0, 0.0);
}

void main() {
  // Same steps as the ground, see VS_SRC. Tiles of the sea overlap a little, or its floor would shine
  // through where neighbors of different sizes do not follow the swell alike.
  vec3 axU = axisU(uFace), axV = axisV(uFace);
  vec2 mid = uOrigin + 0.5 * uStep, at = mid + (aGridUV - 0.5) * uStep;
  vec2 fromMid = (aGridUV - 0.5) * uStep * (1.0 + 0.0015 * (1.0 - uFresh));
  vec3 e = (axU * fromMid.x + axV * fromMid.y) / sqrt(1.0 + dot(mid, mid));
  float q = 2.0 * dot(uCenter, e) + dot(e, e), root = sqrt(1.0 + q);
  vec3 shift = e - (uCenter + e) * (q / (root * (1.0 + root)));
  vDir = uCenter + shift;
  vUV = aGridUV;
  vDetail = uDetail + aGridUV * (uStep * 32768.0);
  vHeight = aRelief.x;

  // On shores, the sheet of water lies on the ground as far up as waves run: the shader tells where it ends.
  float lift = (uFresh > 0.5 ? aRelief.x : clamp(aRelief.x, 0.0, uSwash * 0.034 / 8000.0)) * uReliefScale;
  // The swell really lifts the sea near the camera, as long as the mesh is fine enough to follow it.
  float depth = -aRelief.x * 8000.0 / 0.034, away = length(uFromCam + shift) * uMetres, mesh = uStep * 512.0 * uCellM;
  float moves = (1.0 - uFresh) * smoothstep(1.0, 25.0, depth) * (1.0 - smoothstep(250.0, 1100.0, away)) * (1.0 - smoothstep(9.0, 22.0, mesh));
  if (moves > 0.0) lift += moves * uSwellM * (textureLod(uWaves, vec3(vDetail * uMatScale.z, 0.0), 0.0).z * 2.0 - 1.0) / uMetres;
  vRel = uFromCam + shift + vDir * lift;

  float invLen = 1.0 / sqrt(1.0 + dot(at, at));
  vec3 flatU = (axU - vDir * dot(axU, vDir)) * invLen, flatV = (axV - vDir * dot(axV, vDir)) * invLen;
  vRise = aRelief.yz * uReliefScale / vec2(length(flatU), length(flatV));
  vAlongU = normalize(flatU);
  vAlongV = normalize(flatV);
  gl_Position = uViewProjRot * vec4(vRel, 1.0);
}`;

const WATER_FS = `#version 300 es
precision highp float;
precision highp sampler2DArray;

in vec2 vUV, vDetail;
in vec3 vDir, vRel, vAlongU, vAlongV;
in float vHeight;
in vec2 vRise;

uniform mat4 uViewProjRot;
uniform sampler2D uTex, uSpace, uScene, uShore;
uniform sampler2DArray uWaves;
uniform vec3 uLightDir, uMatScale, uCut;
uniform float uFresh, uSwash, uReliefScale, uNatural, uSatellite, uNight, uTime, uCellM, uMetres, uStep, uHighest, uTurn;
uniform int uQuality;
out vec4 outColor;
${LIGHT_GLSL}
${DEPTH_GLSL}
${SUN_SHADE}
${SHADOW_GLSL}

// ---------------- Waves ----------------
struct Waves { vec2 slope; float rough2; float high; float gust; };
const mat2 STRAIGHT = mat2(1.0), TURNED = mat2(2.0, 1.0, -1.0, 2.0) * 0.5;

vec4 waveTexel(vec2 q, vec2 qx, vec2 qy, float scale, mat2 turn, float layer) {
  mat2 m = turn * scale;
  vec4 w = textureGrad(uWaves, vec3(m * q, layer), m * qx, m * qy);
  return vec4((w.xy * 2.0 - 1.0) * turn, w.z * 2.0 - 1.0, w.w);
}

// Slow blotches in about [-1, 1], everything repeating within the 1024 cells of the lattice
float blotch(vec2 q, vec2 qx, vec2 qy, float scale, vec2 drift) {
  return textureGrad(uWaves, vec3(q * scale + drift, 3.0), qx * scale, qy * scale).z * 2.0 - 1.0;
}

// Slope of the surface at a point: swell, waves & ripples of about 640, 80 and 10 m of pattern. Those
// too small for a pixel are not lost: they come back as roughness, which spreads the glitter.
Waves wavesAt(vec2 q, vec2 qx, vec2 qy, float swell, float chop) {
  float footprint = max(length(qx), length(qy));
  Waves w;
  // Gusts ruffle the water in patches that drift with the wind.
  float seenFrom = 1.0 - smoothstep(130.0, 500.0, footprint * uCellM); // satellites see neither gusts nor swell
  mat2 skew = mat2(2.0, 1.0, -1.0, 2.0);
  float gust = (blotch(q, qx, qy, 1.0 / 16.0, uTime * vec2(0.0021, 0.0013)) * 0.5 + blotch(skew * q, skew * qx, skew * qy, 1.0 / 128.0, uTime * vec2(-0.0009, 0.0007)) * 0.5
    + blotch(q, qx, qy, 1.0 / 512.0, uTime * vec2(0.0004, -0.0003)) * 0.6) * seenFrom;
  w.gust = clamp(0.5 + 0.7 * gust, 0.0, 1.0);
  float force = chop * mix(0.60, 1.25, w.gust);
  vec4 a = waveTexel(q, qx, qy, uMatScale.z, STRAIGHT, 0.0) * vec4(vec2(swell), 1.0, swell * swell);
  // Two crossed copies of the smaller ones hide how they repeat.
  vec4 b = waveTexel(q, qx, qy, uMatScale.y, STRAIGHT, 1.0), c = waveTexel(q, qx, qy, uMatScale.y * 0.5, TURNED, 1.0);
  vec4 d = waveTexel(q, qx, qy, uMatScale.x, STRAIGHT, 2.0), e = waveTexel(q, qx, qy, uMatScale.x * 0.5, TURNED, 2.0);
  vec2 small = (b.xy + c.xy + d.xy + e.xy) * 0.72 * force;
  float all = a.w + (b.w + c.w + d.w + e.w) * 0.52 * force * force;
  float seen = dot(a.xy, a.xy) + (dot(b.xy, b.xy) + dot(c.xy, c.xy) + dot(d.xy, d.xy) + dot(e.xy, e.xy)) * 0.52 * force * force;
  w.slope = a.xy + small;
  if (footprint * uCellM < 0.12) {
    vec4 f = waveTexel(q, qx, qy, uMatScale.x * 4.0, TURNED, 2.0), g = waveTexel(q, qx, qy, uMatScale.x * 7.0, STRAIGHT, 2.0);
    w.slope += (f.xy + g.xy) * 0.42 * force * (1.0 - smoothstep(0.03, 0.12, footprint * uCellM));
  }
  w.rough2 = max(all - seen, 0.0) + mix(0.0012, 0.010, smoothstep(1.0, 25.0, footprint * uCellM)) * force;
  w.high = a.z * 0.6 * swell + (b.z + c.z) * 0.35;
  // From high up, a long swell keeps the sea alive where real waves are too small to be seen.
  float far = smoothstep(0.008, 0.05, footprint * uMatScale.z), wide = smoothstep(0.008, 0.05, footprint * uMatScale.z / 8.0);
  if (far * seenFrom * swell > 0.0) {
    float near = max(uMatScale.z / 8.0, 1.0 / 512.0), away = max(uMatScale.z / 64.0, 1.0 / 512.0);
    vec2 f = waveTexel(q, qx, qy, near, STRAIGHT, 0.0).xy + waveTexel(q, qx, qy, near, TURNED, 1.0).xy * 0.7;
    vec2 g = waveTexel(q, qx, qy, away, STRAIGHT, 0.0).xy + waveTexel(q, qx, qy, away, TURNED, 1.0).xy * 0.7;
    w.slope += (f * far * 0.30 + g * wide * 0.22) * swell * seenFrom;
  }
  return w;
}

// Ripples carried along by a stream: two copies take turns, each fading out before it is stretched too far.
vec3 stream(vec2 q, vec2 qx, vec2 qy, vec2 flow, float scale) {
  float turn = uTime * 0.35, a = fract(turn), b = fract(turn + 0.5), share = abs(a * 2.0 - 1.0);
  vec4 u = waveTexel(q - flow * (a / 0.35), qx, qy, scale, STRAIGHT, 2.0), v = waveTexel(q - flow * (b / 0.35) + 0.37, qx, qy, scale, STRAIGHT, 2.0);
  return mix(u.xyz, v.xyz, share);
}

// ---------------- Shores ----------------
float hash21(uvec2 p) {
  uint h = p.x * 0x9E3779B1u ^ p.y * 0x85EBCA6Bu;
  h = (h ^ (h >> 15)) * 0x2C1B3C6Du;
  h = (h ^ (h >> 12)) * 0x297A2D39u;
  return float((h ^ (h >> 15)) >> 8) * (1.0 / 16777216.0);
}
// Smooth noise in [0, 1] that never comes back, unlike the patterns of the waves
float soft(vec2 p) {
  vec2 c = floor(p), f = p - c;
  uvec2 i = uvec2(ivec2(c) + 65536);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash21(i), hash21(i + uvec2(1u, 0u)), f.x), mix(hash21(i + uvec2(0u, 1u)), hash21(i + 1u), f.x), f.y);
}
// How far a point is from the border between the two closest bubbles, whose centers drift
float bubbles(vec2 p, float turn) {
  vec2 c = floor(p), f = p - c;
  float a = 9.0, b = 9.0;
  for (int k = 0; k < 9; k++) {
    vec2 o = vec2(k % 3, k / 3) - 1.0;
    uvec2 i = uvec2(ivec2(c + o) + 65536);
    vec2 r = o + 0.5 + 0.42 * sin(turn + 6.2832 * vec2(hash21(i), hash21(i + 7919u))) - f;
    float d = dot(r, r);
    if (d < a) { b = a; a = d; } else if (d < b) b = d;
  }
  return sqrt(b) - sqrt(a);
}
// Foam seen from close: froth that tears into threads along the borders of bubbles as there is less of it, then into
// specks. "m" is in metres.
float foamWeb(vec2 m, float pixel, float amount) {
  if (amount <= 0.004) return 0.0;
  float patches = soft(m * 0.21 + 13.0) * 0.45 + soft(m * 0.63 + 29.0) * 0.33 + soft(m * 1.9 + 47.0) * 0.22;
  float full = clamp(amount * 1.25 + (patches - 0.5) * 1.5 * smoothstep(0.0, 0.3, amount) - 0.12, 0.0, 1.0);
  float seen = 1.0 - smoothstep(0.15, 0.7, pixel);
  if (full <= 0.0 || seen <= 0.0) return full * 0.75;
  // Bubbles of all sizes, stretched & torn: no two cells look alike.
  vec2 bent = m + 1.3 * vec2(soft(m * 0.7), soft(m * 0.7 + 41.0)) + 0.42 * vec2(soft(m * 2.3 + 7.0), soft(m * 2.3 + 71.0)) + 0.14 * vec2(soft(m * 7.0 + 3.0), soft(m * 7.0 + 19.0));
  float large = bubbles(bent * 0.95, uTime * 0.35), small = bubbles(bent * 2.9 + 5.0, uTime * 0.6);
  // What is too small for a pixel would only sparkle.
  float finer = 1.0 - smoothstep(0.10, 0.32, pixel), finest = 1.0 - smoothstep(0.02, 0.10, pixel);
  float grain = (soft(m * 9.0) - 0.5) * 0.6 * finest + (soft(m * 23.0) - 0.5) * 0.4 * (1.0 - smoothstep(0.01, 0.04, pixel));
  float hole = mix(large * 0.85, min(large * 0.85, 0.30 + small * 0.75), finer) + 0.30 * grain;
  float wide = full * full * 1.05;
  float froth = 1.0 - smoothstep(wide - 0.10 - 0.5 * pixel, wide + 0.16 + 0.8 * pixel, hole);
  return mix(full * 0.75, froth * smoothstep(0.0, 0.18, full), seen);
}

// Lace of foam: the more there is, the wider its threads
float foamLace(vec2 q, vec2 qx, vec2 qy, float amount) {
  float a = blotch(q, qx, qy, uMatScale.x * 0.5, uTime * vec2(0.011, -0.007)), b = blotch(q, qx, qy, uMatScale.x * 2.0, uTime * vec2(-0.013, 0.017));
  float web = 1.0 - min(abs(a) * 1.6, 1.0) * 0.6 - min(abs(b) * 1.8, 1.0) * 0.5;
  // Finer threads & bubbles, seen from a few meters
  float c = blotch(q, qx, qy, uMatScale.x * 7.0, uTime * vec2(0.05, 0.04)), d = blotch(q, qx, qy, uMatScale.x * 26.0, uTime * vec2(-0.06, 0.08));
  float close = 1.0 - smoothstep(0.02, 0.10, max(length(qx), length(qy)) * uCellM);
  web += (0.16 - min(abs(c) * 1.8, 1.0) * 0.34 - min(abs(d) * 1.6, 1.0) * 0.16) * close;
  return smoothstep(1.0 - amount, mix(1.35, 1.18, close) - amount, web + 0.27);
}

// ---------------- Light ----------------
vec2 onScreen(vec3 p, out float along) {
  vec4 clip = uViewProjRot * vec4(p, 1.0);
  along = clip.w;
  return clip.xy / clip.w * 0.5 + 0.5;
}

// What stands above the water in the direction R, and how sure it is: the ray is followed on the screen up to
// its edge, or until it is above all mountains. Faint reflections ("share" of the light) are worth fewer steps.
vec4 reliefSeen(vec3 R, vec3 up, float dist, float share) {
  vec4 behind = vec4(0.0);
  if (uQuality < 1) return behind;
  int steps = int(mix(6.0, uQuality > 1 ? 15.0 : 9.0, smoothstep(0.05, 0.35, share)));
  // Along a line of the screen, one over the distance changes evenly.
  vec4 a = uViewProjRot * vec4(vRel, 1.0), b = uViewProjRot * vec4(R, 0.0);
  float reach = min(max(25.0 * dist, 4000.0 / uMetres), uHighest / max(dot(R, up), 1e-3));
  if (b.w < 0.0) reach = min(reach, 0.9 * a.w / -b.w);
  b = a + b * reach;
  vec3 from = vec3(a.xy / a.w * 0.5 + 0.5, 1.0 / a.w), run = vec3(b.xy / b.w * 0.5 + 0.5, 1.0 / b.w) - from;
  vec2 room = (step(vec2(0.0), run.xy) - from.xy) / (run.xy + vec2(lessThan(abs(run.xy), vec2(1e-7))) * 1e-6);
  run *= clamp(min(room.x, room.y), 0.0, 1.0);
  // Other steps at each picture, which add up over time
  float noise = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))) + uTurn), before = 0.0;
  for (int i = 0; i < steps; i++) {
    float t = pow((float(i) + 0.3 + 0.7 * noise) / float(steps), 1.4);
    vec3 p = from + run * t;
    float d = textureLod(uDepth, p.xy, 0.0).r, there = alongView(d);
    // The depth of the picture is too coarse far away to tell the water from its own floor.
    float doubt = 3.0 * there * there / (uLens.z * 1.6e7) + 0.0004 * dist;
    if (!isSky(d) && 1.0 / p.z > there + doubt) {
      // The bed of the lake it comes from does not count.
      vec3 found = placeAt(p.xy, d) - vRel;
      if (dot(found, up) + 0.5 * dot(found, found) < 2.0 / uMetres + 0.002 * length(found)) {
        before = t;
        continue;
      }
      for (int k = 0; k < 5; k++) {
        float middle = 0.5 * (before + t);
        p = from + run * middle;
        there = alongView(textureLod(uDepth, p.xy, 0.0).r);
        if (1.0 / p.z > there) t = middle; else before = middle;
      }
      vec2 rim = smoothstep(vec2(0.5), vec2(0.40, 0.46), abs(p.xy - 0.5));
      vec4 hit = vec4(textureLod(uScene, p.xy, 0.0).rgb, rim.x * rim.y);
      if (1.0 / p.z - there < 0.12 / p.z) return hit;
      // Far behind what is seen there, the ray only passed under its edge. If it meets nothing else, this
      // color is still a better guess than the sky, unless it belongs to something on this side of the water.
      if (behind.a == 0.0 && there > a.w) behind = hit;
    }
    before = t;
  }
  return behind;
}

// Glitter of the sun on facets spread as in the model of Trowbridge & Reitz (GGX)
vec3 glitterOf(vec3 N, vec3 V, vec3 L, float rough2, vec3 sun) {
  vec3 H = normalize(L + V);
  float nl = clamp(dot(N, L), 0.0, 1.0), nv = clamp(dot(N, V), 0.02, 1.0), nh = clamp(dot(N, H), 0.0, 1.0);
  float d = nh * nh * (rough2 - 1.0) + 1.0;
  float vis = 0.5 / max(nl * sqrt(nv * nv * (1.0 - rough2) + rough2) + nv * sqrt(nl * nl * (1.0 - rough2) + rough2), 1e-4);
  float fresnel = 0.02 + 0.98 * pow(1.0 - clamp(dot(H, V), 0.0, 1.0), 5.0);
  return sun * min(rough2 / (d * d) * vis * fresnel * nl, 60.0);
}

struct Optics { vec3 dims; vec3 glows; }; // share of the light lost per metre, and matte color of bottomless water

// Lakes & rivers: milky ones stay so, and mud clouds the rivers of plains. Around a mouth, what is painted is partly
// the sea ("salt" is its share): all rivers have the same color there.
const vec3 RIVER = vec3(46.0, 104.0, 150.0) / 255.0;
Optics freshOptics(vec3 painted, float salt) {
  painted = mix(painted, RIVER, smoothstep(0.0, 0.25, salt));
  float luma = dot(painted, vec3(0.299, 0.587, 0.114));
  return Optics(mix(vec3(0.55, 0.20, 0.24), vec3(0.9, 0.7, 0.9), smoothstep(0.40, 0.62, luma)), mix(vec3(0.012, 0.026, 0.026), toLinear(painted), 0.16 + 0.5 * smoothstep(0.42, 0.62, luma)));
}
// Warm seas are clear & blue, cold ones greener & murkier.
Optics seaOptics(vec3 up) {
  float cold = smoothstep(0.50, 0.88, abs(up.y));
  return Optics(mix(vec3(0.34, 0.062, 0.030), vec3(0.46, 0.185, 0.150), cold), mix(vec3(0.0035, 0.0185, 0.0330), vec3(0.0070, 0.0205, 0.0265), cold));
}
// Both waters mix little by little around the mouths of rivers, the same way on both sides of the shoreline.
Optics mixed(Optics a, Optics b, float t) { return Optics(mix(a.dims, b.dims, t), mix(a.glows, b.glows, t)); }

float fromSpace(float dist) { return uSatellite * smoothstep(0.004, 0.04, dist); }

void main() {
  if (uCut.z > 0.5 && dot(vDir.xz, uCut.xy) > 0.70710678 * length(vDir.xz)) discard;
  bool fresh = uFresh > 0.5;
  if (fresh ? vHeight <= 0.0 : vHeight >= (uNatural < 1.0 ? 0.0 : uSwash * 0.034 / 8000.0)) discard;
  vec2 qx = dFdx(vDetail), qy = dFdy(vDetail);
  vec3 up = normalize(vDir), L = normalize(uLightDir);
  float dist = length(vRel), space = fromSpace(dist), pixelM = max(length(qx), length(qy)) * uCellM;
  vec3 V = -vRel / dist;
  // From space, the ground is lit from behind the camera too, unless the axis is shown with its real nights.
  vec3 day = normalize(mix(L, V, 0.65 * smoothstep(0.002, 0.08, dist) * (1.0 - uNight)));
  float cosV = clamp(dot(up, V), 0.0, 1.0);
  float shade = sunShade(texture(uLight, (vUV * 255.0 + 0.5) / 256.0).z, up, L);
  shade = min(shade, sunReaches(vRel, up));
  vec3 sun = sunLight(up, day) * shade, ambient = skyLight(up, up, day);
  vec3 painted = texture(uTex, vUV).rgb;
  float luma = dot(painted, vec3(0.299, 0.587, 0.114));
  vec3 floorRise = vAlongU * vRise.x + vAlongV * vRise.y;
  float slope = length(vRise);

  // Maps keep the colors of their floor under a thin even veil.
  if (uNatural < 1.0) {
    float veil = 0.10 + 0.35 * pow(1.0 - cosV, 5.0);
    outColor = vec4(fromDisplay(vec3(0.24, 0.44, 0.71)) * veil, veil);
    return;
  }

  Waves w;
  Optics water;
  float depth, covers = 1.0, foam = 0.0, ice = 0.0; // depth in real metres
  float river = 0.0; // share of river water in the sea
  if (fresh) {
    // The server tells where fresh water is & how deep: the blue of the map would spread over banks & walls.
    vec4 here = texture(uShore, (vUV * 255.0 + 0.5) / 256.0);
    float salty = smoothstep(0.0, 0.25, here.a), salt = here.a; // share of sea water
    float ragged = 0.10 * (soft(vDetail * uCellM * 0.35) - 0.5) * (1.0 - smoothstep(0.5, 4.0, pixelM));
    covers = smoothstep(0.22, 0.62, here.r + ragged) * mix(1.0 - smoothstep(0.30, 0.70, slope), 1.0, salty) * (1.0 - space) * smoothstep(mix(0.02, -0.02, salty), mix(0.15, 0.0, salty), vHeight * 8000.0 / 0.034);
    if (covers < 0.004) discard;
    depth = (0.05 + 16.0 * here.g * here.g) * smoothstep(0.15, mix(0.9, 0.5, salty), here.r);

    // Streams follow the slope of their bed, ruffled where it is steep; lakes only know the wind.
    float runs = smoothstep(0.0008, 0.006, slope);
    runs *= 1.0 - salty;
    w = wavesAt(vDetail, qx, qy, 0.0, mix(mix(0.34, 0.16, runs), 0.60, salt));
    if (runs > 0.01 && pixelM < 6.0) {
      vec2 flow = -vRise / max(slope, 1e-5) * (0.5 + 5.0 * sqrt(slope)) / uCellM;
      float rapid = smoothstep(0.02, 0.14, slope), seen = 1.0 - smoothstep(1.5, 6.0, pixelM);
      vec3 r = stream(vDetail, qx, qy, flow, uMatScale.x), s = stream(vDetail, qx, qy, flow * 1.3, uMatScale.x * 4.0);
      w.slope += (r.xy * 0.7 + s.xy * 0.6) * runs * mix(0.45, 1.5, rapid) * seen;
      w.high += r.z * 0.5;
      foam = rapid * smoothstep(0.35 - 0.5 * rapid, 0.9, r.z * 0.6 + s.z * 0.5 + 0.25) * seen + rapid * 0.25 * (1.0 - seen);
    }
    water = mixed(freshOptics(painted, salt), seaOptics(up), salt);
  } else {
    float ground = vHeight * 8000.0 / 0.034; // of the shore or, below 0, of the floor
    float real = max(slope / max(uSteep, 1.0), 0.002); // its slope
    vec4 here = texture(uShore, (vUV * 255.0 + 0.5) / 256.0);
    float off = (here.b * 2.0 - 1.0) * abs(here.b * 2.0 - 1.0) * 300.0; // metres off the shoreline
    // Around the mouth of a river, its water covers the shoreline & no wave breaks on it.
    river = here.r;
    float calm = smoothstep(0.02, 0.30, river);
    float sandy = here.a, close = 1.0 - smoothstep(1.5, 5.0, pixelM);
    vec2 m = vDetail * uCellM;

    // Each wave runs up the beach, slows down, then drains back, each stretch of shore in its own time.
    float level = 0.0, uneven = 0.0, pulse = 0.0;
    if (close > 0.0 && abs(off + 90.0) < 170.0) {
      uneven = 1.3 * soft(m / 118.0) + 0.45 * soft(m / 37.0 + 11.0);
      float turn = uTime / 9.0 + uneven, s = fract(turn);
      pulse = s < 0.36 ? sin(1.5708 * s / 0.36) : 0.5 + 0.5 * cos(3.14159 * (s - 0.36) / 0.64);
      float strong = 0.45 + 0.9 * soft(m / 61.0 + 23.0 * mod(floor(turn), 7.0));
      // Its edge is made of lobes.
      float lobes = 0.16 * (soft(m / 9.0 + 3.0) - 0.4) + 0.07 * (soft(m / 2.4 + 17.0) - 0.5) + 0.02 * (soft(m / 0.6) - 0.5);
      level = max(mix(0.16, 0.50, sandy) * strong * pulse + lobes * (0.4 + 0.6 * pulse), 0.0) * close * smoothstep(-48.0, -26.0, off) * smoothstep(80.0, 30.0, off);
    }
    level = mix(level, 0.0, calm);
    depth = max(level - ground, 0.0);
    depth = mix(depth, max(depth, 16.0 * here.g * here.g), calm);
    float blur = clamp(fwidth(ground), 0.012, 3.0);
    covers = smoothstep(-0.5 * blur, 0.5 * blur + 0.015 * close, level - ground);
    covers = max(covers, calm * step(ground, 0.0));
    if (covers < 0.004) discard;

    w = wavesAt(vDetail, qx, qy, smoothstep(1.0, 25.0, depth), mix(mix(0.55, 1.0, smoothstep(0.0, 15.0, depth)) * smoothstep(-0.1, 1.2, depth), 0.47, river));

    float surf = exp(-depth / 1.8) * (1.0 - smoothstep(0.12, 0.5, real)) * smoothstep(160.0, 60.0, off);
    if (close > 0.0) {
      float amount = 0.0;
      if (off < 170.0) {
        // Rollers follow the shore, closer & closer to each other. They rise over shallows & break in stretches.
        float at = max(off, 0.0), phase = at / (15.0 + 0.10 * at) + uTime / 9.0 + uneven, number = floor(phase), behind = phase - number;
        float rises = smoothstep(3.4, 1.5, depth) * smoothstep(0.10, 0.50, depth) * smoothstep(165.0, 95.0, off);
        float breaks = rises * smoothstep(0.34, 0.62, soft(m / 47.0 + 31.0 * mod(number, 11.0)) * 0.75 + soft(m / 15.0 + 5.0 * mod(number, 11.0)) * 0.25) * mix(0.75, 1.0, sandy);
        // A steep front throws foam, which thins out behind it.
        amount = breaks * (1.05 * exp(-behind * 11.0) * smoothstep(0.0, 0.05, behind) + 0.42 * exp(-behind * 2.6));
        vec2 seaward = -vRise / max(slope, 1e-5);
        rises *= 1.0 - calm;
        w.slope += seaward * rises * close * (0.40 * exp(-behind * 9.0) - 0.26 * exp(-(1.0 - behind) * 7.0));
        w.high += rises * (exp(-(1.0 - behind) * 6.0) - 0.2);
        // The edge of the sheet of water carries a line of foam, and leaves a web behind it.
        float edge = level - ground;
        amount = max(amount, close * smoothstep(5.0, -2.0, off - 6.0) * (0.85 * exp(-max(edge, 0.0) / 0.035) * (0.35 + 0.65 * pulse) + 0.34 * exp(-max(edge, 0.0) / 0.22)));
        // Between rocks, it churns at each wave.
        float churn = (1.0 - sandy) * exp(-max(off, 0.0) / 9.0) * smoothstep(0.25, 0.75, soft(m / 13.0 + 3.0) * 0.6 + soft(m / 4.0 + 9.0) * 0.4 + 0.25 * pulse);
        amount = max(amount, 0.80 * churn);
      }
      amount = clamp(amount, 0.0, 1.0);
      foam = foamWeb(m, pixelM, amount);
      // A few whitecaps on the highest crests, where the wind blows
      float caps = 0.46 * smoothstep(0.50, 0.95, w.high) * smoothstep(0.45, 0.9, w.gust) * smoothstep(8.0, 30.0, depth);
      if (caps > 0.02) foam = max(foam, foamLace(vDetail, qx, qy, caps) * smoothstep(0.02, 0.18, caps));
    }
    // From further away, all that is left of the surf is a thin pale line, broken here & there.
    float line = exp(-max(off, 0.0) / (7.0 + 0.8 * pixelM)) * smoothstep(0.25, 0.75, soft(m / 260.0) * 0.6 + soft(m / 90.0) * 0.4) * step(0.003, here.b);
    foam = (1.0 - calm) * mix(0.42 * line * (1.0 - smoothstep(25.0, 90.0, pixelM)), foam, close) * 0.94;

    // All seas are cloudy where waves stir the sand.
    water = mixed(seaOptics(up), freshOptics(painted, 1.0), river);
    float stirred = (1.0 - calm) * exp(-depth / 1.6) * smoothstep(0.1, 0.8, depth) * sandy * smoothstep(120.0, 30.0, off);
    water.dims += vec3(0.10, 0.09, 0.12) * stirred;
    water.glows += vec3(0.030, 0.040, 0.034) * stirred;
    if (uSatellite > 0.5) {
      // Seen from space, shallows are pale, not as vivid as they are painted.
      vec3 seen = toLinear(texture(uSpace, vUV).rgb);
      seen = mix(seen, vec3(dot(seen, vec3(0.2126, 0.7152, 0.0722))), smoothstep(0.03, 0.25, seen.g) * 0.45);
      water.glows = mix(water.glows, seen * 0.8 / (1.0 + 5.0 * seen.g), space);
    }

    // Floes float at the surface: water only shows between them.
    ice = smoothstep(0.66, 0.82, luma) * smoothstep(-0.02, 0.05, painted.b - painted.r);
    foam *= 1.0 - ice;
  }
  vec3 N = normalize(up - vAlongU * w.slope.x - vAlongV * w.slope.y);
  // A facet turned away from the eye is hidden by the one before it.
  N = normalize(N + V * max(0.03 - dot(N, V), 0.0));

  // ---- What lies below, where the bent ray meets it
  vec3 T = refract(-V, N, 1.0 / 1.34);
  float sink = max(-dot(T, up), 0.3), along;
  vec2 here = onScreen(vRel, along), uv = here;
  float drawn = max(uSteep, 1.0) / uMetres; // length of a real metre of depth, as it is drawn
  if (space < 1.0) {
    float floorAt = alongView(textureLod(uDepth, here, 0.0).r);
    // The depth of the picture knows the stones & plants, but loses its accuracy far away.
    float blur = along * along / (uLens.z * 8.0e6), sure = 1.0 - smoothstep(0.05, 0.4, blur / max(depth * drawn, 1e-9));
    sure = fresh ? 0.0 : sure * (1.0 - smoothstep(0.0, 0.3, river));
    float under = max((floorAt - along) / along * dist * cosV / drawn, 0.0);
    float bottom = mix(depth, min(under, depth * 2.0 + 1.0), sure), at;
    vec2 bent = onScreen(vRel + T * (min(bottom, 25.0) * drawn / sink), at);
    if (all(lessThan(abs(bent - 0.5), vec2(0.5)))) {
      float there = alongView(textureLod(uDepth, bent, 0.0).r);
      if (there > along * (fresh ? 0.9995 : 1.0)) {
        uv = bent;
        bottom = mix(bottom, clamp(dot(vRel - placeAt(bent, textureLod(uDepth, bent, 0.0).r), up) / drawn, 0.0, depth * 2.0 + 1.0), sure);
      }
    }
    depth = max(bottom, 0.0);
  }
  float sunSink = sqrt(1.0 - (1.0 - pow(max(dot(up, L), 0.0), 2.0)) / 1.80);
  vec3 down = exp(-water.dims * depth / sunSink), back = exp(-water.dims * depth / sink);
  vec3 below = textureLod(uScene, uv, 0.0).rgb;
  // Waves gather the light in moving threads on the shallow floor.
  if (depth < 12.0 && pixelM < 0.8) {
    vec2 q = vDetail + vec2(dot(T, vAlongU), dot(T, vAlongV)) * depth / sink / uCellM;
    float a = waveTexel(q, qx, qy, uMatScale.x, STRAIGHT, 2.0).z + waveTexel(q, qx, qy, uMatScale.x * 0.5, TURNED, 2.0).z;
    float thread = pow(max(1.0 - abs(a) * 1.5, 0.0), 4.0) - 0.16;
    below *= 1.0 + 1.5 * thread * smoothstep(0.05, 0.8, depth) * exp(-depth / 5.0) * (1.0 - smoothstep(0.2, 0.8, pixelM)) * shade * smoothstep(0.0, 0.4, dot(up, L));
  }
  float cosL = max(dot(normalize(mix(up, N, 0.5)), day), 0.0);
  vec3 lit = sun * cosL + ambient;
  vec3 body = below * down * back * (1.0 - space) + water.glows * lit * (1.0 - down * back * (1.0 - space));
  // Light comes through the crests of the waves that stand between the sun & the eye.
  body += water.glows * vec3(1.0, 1.6, 1.0) * sun * max(w.high, 0.0) * pow(clamp(0.5 - 0.5 * dot(V, L), 0.0, 1.0), 3.0) * (1.0 - cosV) * 2.5 * (1.0 - space);

  // ---- What the surface sends back
  float rough = sqrt(w.rough2), nv = clamp(dot(N, V), 0.03, 1.0);
  float fresnel = 0.02 + 0.98 * pow(1.0 - nv, 5.0 * exp(-2.69 * rough)) / (1.0 + 22.7 * pow(rough, 1.5));
  // Waves too small to be seen send back a sky higher than a mirror would.
  vec3 R = reflect(-V, N);
  R = normalize(R + up * (max(0.02 - dot(R, up), 0.0) + 0.35 * rough));
  vec3 mirrored = skyGlow(R, up, L);
  if (fresnel > 0.05 && dist < 0.02) {
    vec3 calm = normalize(mix(up, N, 0.24)), Rc = reflect(-V, calm);
    vec4 relief = reliefSeen(normalize(Rc + up * max(0.01 - dot(Rc, up), 0.0)), up, dist, fresnel);
    mirrored = mix(mirrored, relief.rgb, relief.a * (1.0 - smoothstep(0.012, 0.02, dist)));
  }
  // From space, a wide & faint gleam: the sun of close views has no reason to stand there.
  float high = smoothstep(0.004, 0.08, dist) * (1.0 - uNight);
  vec3 glitter = glitterOf(N, V, L, clamp(w.rough2 + 0.16 * high, 0.0008, 1.0), sunLight(up, L) * shade) * (1.0 - 0.9 * high);

  vec3 color = mix(body, mirrored, fresnel) + glitter;
  color = mix(color, vec3(0.82, 0.85, 0.86) * lit * (0.86 + 0.14 * foam), foam);
  outColor = vec4(color, 1.0) * covers * (1.0 - ice);
}`;

const water = {
  ...linkProgram(WATER_VS, WATER_FS, [
    "uViewProjRot", "uCenter", "uFromCam", "uFace", "uOrigin", "uDetail", "uStep", "uReliefScale", "uFresh", "uSwash", "uCellM", "uMetres", "uMatScale", "uSwellM",
    "uWaves", "uShore", "uTex", "uSpace", "uScene", "uLight", "uSteep", "uLightDir", "uCut", "uNatural", "uSatellite", "uNight", "uTime", "uHighest",
    "uQuality", "uTurn", "uDepth", "uLens", "uShift", "uRight", "uTop", "uForward"]),
  under: null, // the ground alone, its depth & the shift of the picture, as the water sees them
};
frame.add("opaque", 90, (ctx) => { water.under = { color: ctx.color, depth: ctx.depth, shift: ctx.shift }; });

// Whether there are lakes or rivers on a tile, from its water & shores
function hasFreshWater(shores) {
  for (let i = 0; i < shores.length; i += 8) if (shores[i] > 40) return true;
  return false;
}

// Highest ground that waves run over (m)
const SWASH_M = 0.95;

// `placeTile` sets where a tile is, for the uniforms given. `repeat` & `cellM`: see renderLoop
function drawWater(drawList, { cam, viewProjRot, reliefExag, near, far, tan, time, cellM, repeat }) {
  const at = water.loc;
  gl.useProgram(water.program);
  nearSun.lend(water.program);
  gl.bindVertexArray(patchGrid.vao);
  gl.uniformMatrix4fv(at.uViewProjRot, false, viewProjRot);
  gl.uniform4f(at.uLens, ...tan, near, far);
  gl.uniform2f(at.uShift, ...water.under.shift);
  gl.uniform1i(at.uQuality, QUALITY);
  gl.uniform1f(at.uTurn, (state.frameCounter * 0.618034) % 1);
  gl.uniform3f(at.uRight, ...cam.camRight);
  gl.uniform3f(at.uTop, ...cam.camUp);
  gl.uniform3f(at.uForward, ...cam.camFwd);
  gl.uniform3f(at.uLightDir, ...cam.lightDir);
  gl.uniform3f(at.uMatScale, repeat, repeat / 8, repeat / 64);
  gl.uniform3f(at.uCut, Math.cos(cutaway.lon), Math.sin(cutaway.lon), isCut() ? 1 : 0);
  gl.uniform1f(at.uReliefScale, reliefExag);
  // Trees stand up to 60 m above the ground.
  gl.uniform1f(at.uHighest, reliefExag * drawList.reduce((most, item) => Math.max(most, item.entry.maxH), 0) + 60 / (state.params.planet.radius_km * 1000));
  gl.uniform1f(at.uNatural, state.view.layer === "physical" ? 1 : 0.25);
  gl.uniform1f(at.uNight, state.showAxis ? 1 : 0);
  gl.uniform1f(at.uTime, time % 7000); // a whole number of rollers
  gl.uniform1f(at.uCellM, cellM);
  gl.uniform1f(at.uMetres, state.params.planet.radius_km * 1000);
  gl.uniform1f(at.uSwellM, (64 * cellM) / repeat / (2 * Math.PI) / waves.layers[0].height);
  gl.uniform1i(at.uTex, 0);
  gl.uniform1i(at.uSpace, 5);
  gl.uniform1i(at.uWaves, 7);
  gl.uniform1i(at.uLight, 8);
  gl.uniform1i(at.uShore, 11);
  gl.uniform1f(at.uSwash, SWASH_M);
  frame.bind(9, at.uDepth, water.under.depth);
  frame.bind(10, at.uScene, water.under.color);
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  for (const fresh of state.view.layer === "physical" ? [0, 1] : [0]) {
    gl.uniform1f(at.uFresh, fresh);
    // Lakes, rivers & the waves that run up a beach lie on the very mesh of the ground.
    gl.enable(gl.POLYGON_OFFSET_FILL);
    gl.polygonOffset(-2, -8);
    for (const item of drawList) {
      const { entry, part } = item;
      if (fresh ? !entry.fresh : entry.minH >= (SWASH_M * 0.034) / 8000) continue;
      const mid = cubeToSphere(item.face, item.u0 + 0.5 * item.step, item.v0 + 0.5 * item.step);
      gl.uniform3f(at.uCenter, ...mid);
      gl.uniform3f(at.uFromCam, mid[0] - cam.camPos[0], mid[1] - cam.camPos[1], mid[2] - cam.camPos[2]);
      gl.uniform1i(at.uFace, item.face);
      gl.uniform2f(at.uOrigin, item.u0, item.v0);
      gl.uniform1f(at.uStep, item.step);
      gl.uniform2f(at.uDetail, ((item.u0 + 1) * 32768) % 1024, ((item.v0 + 1) * 32768) % 1024);
      gl.uniform1f(at.uSatellite, state.satellite && entry.space ? 1 : 0);
      gl.uniform1f(at.uSteep, entry.light ? drawnSteepness(reliefExag) : 0);
      [[0, entry.tex], [5, entry.space], [8, entry.light], [11, entry.shore]].forEach(([unit, tex]) => {
        gl.activeTexture(gl.TEXTURE0 + unit);
        gl.bindTexture(gl.TEXTURE_2D, tex || noRocks);
      });
      gl.bindBuffer(gl.ARRAY_BUFFER, entry.heightBuf);
      gl.vertexAttribPointer(2, 3, gl.FLOAT, false, 16, 0);
      gl.vertexAttribPointer(3, 1, gl.FLOAT, false, 16, 12);
      const grid = part || (item.dense ? patchGrid.dense : patchGrid);
      gl.drawElements(gl.TRIANGLES, grid.surfaceCount, gl.UNSIGNED_SHORT, grid.offset);
    }
  }
  gl.disable(gl.POLYGON_OFFSET_FILL);
  gl.disable(gl.BLEND);
  gl.activeTexture(gl.TEXTURE0);
}
