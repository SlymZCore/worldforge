//! What gives forests their shape: the lie of the land, then fires, storms & regrowth.
//!
//! Where water is scarce, trees keep to hollows & slopes turned away from the sun; where warmth is, they
//! climb the sunny slopes & the ribs between avalanche tracks. Inside a forest, disturbances of
//! every size, many small ones for each large one, leave a mosaic of stands of different ages.

use crate::lod::TILE_TEX_RES;
use world_core::math::{lerp, smoothstep, Vec3};

/// Wavelengths of the noise that draws the outline of woods (m), from one octave to the next.
pub const PATCH_M: f32 = 3350.0;
pub const PATCH_STEP: f32 = 2.3;
pub const OCTAVES: usize = 7;
/// Broader waves, from the largest to the smallest (m), and their height next to that of the first octave.
pub const BROAD: [(f32, f32); 4] = [(90_000.0, 0.30), (39_000.0, 0.30), (17_000.0, 0.35), (7_600.0, 0.45)];
/// Relief says little about hollows & slopes once pixels are this wide (m).
pub const RELIEF_SEEN_M: f32 = 1500.0;

/// Pixels of the relief at least this fine (m) show every hollow that matters to trees.
const FINEST_M: f32 = 18.0;
/// Distances (m) over which slopes, then hollows & ridges are measured, and their limits in pixels.
const SLOPE_M: f32 = 55.0;
const HOLLOW_M: f32 = 260.0;
const MARGIN: usize = 16;

/// Lie of the land at one point.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lay {
    /// Rise over run.
    pub slope: f32,
    /// 1 on slopes facing the sun of noon, -1 on those turned away from it.
    pub sun: f32,
    /// 1 on ridges, -1 in hollows.
    pub rise: f32,
}

/// Relief seen by trees, around one tile. It is read at the same level by all fine tiles, so that
/// woods stay where they are as one comes closer.
pub struct Land {
    nodes: Vec<Lay>,
    side: usize,
    x0: i32,
    y0: i32,
    /// Pixels of the relief per pixel of the tile.
    scale: f64,
}

/// Square of relief that a tile needs, in pixels of the whole face.
pub struct Window {
    pub level: u8,
    pub x0: i32,
    pub y0: i32,
    pub side: usize,
}

impl Window {
    /// `first` is the first level with relief, `(px0, py0)` the first pixel of the tile & its margin.
    pub fn of_tile(level: u8, first: u8, px0: i32, py0: i32, pixel_m: f32) -> Option<Self> {
        if level <= first {
            return None;
        }
        // One level coarser than the tile is enough, and four times faster.
        let mut at = level - 1;
        while at > first && pixel_m * (1u32 << (level - at)) as f32 * 1.9 < FINEST_M * 2.0 {
            at -= 1;
        }
        let scale = 1i32 << (level - at);
        let start = |p: i32| p.div_euclid(scale) - MARGIN as i32;
        let side = (TILE_TEX_RES + 2).div_ceil(scale as usize) + 2 + 2 * MARGIN;
        Some(Self { level: at, x0: start(px0), y0: start(py0), side })
    }
}

/// Lie of the land at one node of the window, at least `MARGIN - 1` away from its sides.
#[inline]
pub(crate) fn lay_at(w: &Window, heights: &[f32], pixel_m: f32, dir: &impl Fn(i32, i32) -> Vec3, x: usize, y: usize) -> Lay {
    let n = w.side;
    let h = |x: usize, y: usize| heights[y * n + x];
    let span = |m: f32, most: usize| ((m / pixel_m).round() as usize).clamp(1, most);
    let (near, far) = (span(SLOPE_M, 4), span(HOLLOW_M, MARGIN - 1).max(2));
    let diagonal = ((far as f32 * 0.7071).round() as usize).max(1);
    let run = 2.0 * near as f32 * pixel_m;
    let (gx, gy) = ((h(x + near, y) - h(x - near, y)) / run, (h(x, y + near) - h(x, y - near)) / run);
    let at = |dx: i32, dy: i32| dir(w.x0 + x as i32 + dx, w.y0 + y as i32 + dy);
    let here = at(0, 0);
    let (ex, ey) = ((at(1, 0) - here).normalize(), (at(0, 1) - here).normalize());
    let down = ex * -gx + ey * -gy;
    // Towards the equator; near it, the sun of noon stands overhead all year round.
    let equator = (here * here.y - Vec3::Y) * here.y.signum();
    let facing = down.dot(equator.normalize()) * smoothstep(0.08, 0.50, here.y.abs());
    let ring = h(x + far, y) + h(x - far, y) + h(x, y + far) + h(x, y - far)
        + h(x + diagonal, y + diagonal) + h(x - diagonal, y + diagonal)
        + h(x + diagonal, y - diagonal) + h(x - diagonal, y - diagonal);
    let mean = (2.0 * h(x, y) + h(x + 1, y) + h(x - 1, y) + h(x, y + 1) + h(x, y - 1)) / 6.0;
    let rise = (mean - ring / 8.0) / (far as f32 * pixel_m);
    Lay { slope: gx.hypot(gy), sun: facing / (0.20 + facing.abs()), rise: rise / (0.05 + rise.abs()) }
}

/// Whether a node of a window is known.
#[inline]
pub(crate) fn has_lay(w: &Window, x: usize, y: usize) -> bool {
    (MARGIN - 1..=w.side - MARGIN).contains(&x) && (MARGIN - 1..=w.side - MARGIN).contains(&y)
}

impl Land {
    /// `heights` are those of the window (m), `dir` gives the direction of its pixels.
    pub(crate) fn empty(w: &Window, level: u8, nodes: Vec<Lay>) -> Self {
        Self { nodes, side: w.side, x0: w.x0, y0: w.y0, scale: 1.0 / f64::from(1u32 << (level - w.level)) }
    }

    pub fn new(w: &Window, level: u8, heights: &[f32], pixel_m: f32, dir: impl Fn(i32, i32) -> Vec3) -> Self {
        let n = w.side;
        let mut nodes = vec![Lay::default(); n * n];
        for y in MARGIN - 1..=n - MARGIN {
            for x in MARGIN - 1..=n - MARGIN {
                nodes[y * n + x] = lay_at(w, heights, pixel_m, &dir, x, y);
            }
        }
        Self { nodes, side: n, x0: w.x0, y0: w.y0, scale: 1.0 / f64::from(1u32 << (level - w.level)) }
    }

    /// Lie of the land at a pixel of the whole face, at the level of the tile.
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> Lay {
        let (fx, fy) = (f64::from(x) * self.scale - f64::from(self.x0), f64::from(y) * self.scale - f64::from(self.y0));
        let (i, j) = (fx as usize, fy as usize);
        let (fx, fy) = ((fx - i as f64) as f32, (fy - j as f64) as f32);
        let n = |dx: usize, dy: usize| &self.nodes[(j + dy) * self.side + i + dx];
        let mix = |f: fn(&Lay) -> f32| lerp(lerp(f(n(0, 0)), f(n(1, 0)), fx), lerp(f(n(0, 1)), f(n(1, 1)), fx), fy);
        Lay { slope: mix(|l| l.slope), sun: mix(|l| l.sun), rise: mix(|l| l.rise) }
    }
}

impl Lay {
    /// How much better (> 0) or worse (< 0) than their surroundings trees fare here.
    pub fn favor(&self, temp_c: f32, humidity: f32) -> f32 {
        let dry = smoothstep(1.45, 0.60, humidity);
        let cold = smoothstep(6.5, 0.0, temp_c);
        // Lack of water: damp hollows & shaded slopes. Lack of warmth: sunny slopes, clear of the cold
        // air & the late snow of hollows. Elsewhere, only the wind & thin soil of ridges matter.
        let water = -0.32 * self.sun - 0.44 * self.rise;
        let warmth = 0.26 * self.sun + 0.18 * self.rise;
        let steep = smoothstep(0.60, 1.05, self.slope);
        // Avalanches keep the gullies of cold mountains open, down into the forest.
        let tracks = smoothstep(4.5, 1.0, temp_c) * smoothstep(0.32, 0.55, self.slope) * smoothstep(-0.20, -0.50, self.rise);
        lerp(-0.12 * self.rise, water, dry) * (1.0 - cold) + warmth * cold - 0.40 * steep - 0.55 * tracks
    }

    /// 1 in damp places, -1 in dry ones.
    pub fn damp(&self) -> f32 {
        (-0.75 * self.rise - 0.45 * self.sun).clamp(-1.0, 1.0)
    }
}

/// State of a stand of trees.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stand {
    /// Share of the canopy lost to a recent disturbance.
    pub open: f32,
    /// 1 where trees are young pioneers, 0 in an old forest.
    pub young: f32,
}

/// Size of the lattice of disturbances (m), octave of the noise that frays their edges, how elongated
/// they are, and whether they are fires. Each size is found as often per square of its own width: there are
/// ~8 times more of them from one size to the next, as measured in real canopies.
const EVENTS: [(f32, usize, f32, bool); 5] =
    [(7000.0, 1, 2.6, true), (2500.0, 2, 2.2, true), (880.0, 3, 1.8, true), (310.0, 4, 1.4, false), (110.0, 5, 1.3, false)];

fn hash(x: i32, y: i32, z: i32, salt: u32) -> u32 {
    let mut v = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA6B) ^ (z as u32).wrapping_mul(0xC2B2_AE35) ^ salt.wrapping_mul(0x27D4_EB2F);
    v = (v ^ (v >> 15)).wrapping_mul(0x2C1B_3C6D);
    v = (v ^ (v >> 12)).wrapping_mul(0x297A_2D39);
    v ^ (v >> 15)
}

/// Next number in `[0, 1)` of a chain started by `hash`.
fn roll(v: &mut u32) -> f32 {
    *v = v.wrapping_mul(0x9E37_79B1).wrapping_add(0x6D2B_79F5);
    *v ^= *v >> 14;
    (*v >> 8) as f32 / (1u32 << 24) as f32
}

/// How often woods burn, in `[0, 1]`: there must be enough of them to burn, and a season dry enough.
pub fn fire(temp_c: f32, humidity: f32) -> f32 {
    let dry = smoothstep(0.30, 0.60, humidity) * smoothstep(2.0, 1.0, humidity);
    let boreal = 0.85 * smoothstep(7.0, 2.0, temp_c);
    0.18 + 0.82 * dry.max(boreal)
}

/// What fires & storms left at `dir`. `damp` is that of the ground, see [`Lay::damp`]. `octaves` are those of the outline of woods, `wind` is a unit vector.
pub fn stand(dir: [f64; 3], octaves: &[f32; OCTAVES], radius_m: f32, pixel_m: f32, wind: Vec3, fire: f32, damp: f32) -> Stand {
    let up = Vec3::new(dir[0] as f32, dir[1] as f32, dir[2] as f32);
    let mut out = Stand::default();
    for (salt, &(size_m, octave, long, burns)) in EVENTS.iter().enumerate() {
        let seen = smoothstep(2.0, 6.0, 0.4 * size_m / pixel_m);
        if seen <= 0.0 {
            break;
        }
        let finer = octaves.get(octave + 1).copied().unwrap_or(0.0);
        let finest = octaves.get(octave + 2).copied().unwrap_or(0.0);
        // Fires climb dry slopes & die out in damp hollows; storms strike ridges first.
        let fray = (1.0 + 1.7 * octaves[octave] + 1.3 * finer + 0.9 * finest + 0.45 * damp).max(0.72);
        // Fires leave islands of living trees behind.
        let spared = smoothstep(0.16, 0.26, finer);
        let often = if burns { fire } else { 0.75 };
        let p = dir.map(|c| c * f64::from(radius_m / size_m));
        let first = p.map(|c| (c - 0.5).floor());
        for corner in 0..8usize {
            let cell = [0, 1, 2].map(|k| first[k] + ((corner >> k) & 1) as f64);
            let mut h = hash(cell[0] as i32, cell[1] as i32, cell[2] as i32, salt as u32 + 1);
            if roll(&mut h) >= often {
                continue;
            }
            let [dx, dy, dz] = [0, 1, 2].map(|k| (p[k] - cell[k]) as f32 - roll(&mut h));
            let d = Vec3::new(dx, dy, dz);
            // Only distances along the ground count; the lattice reaches half a cell away.
            let above = d.dot(up);
            let reach = 0.25 - above * above;
            let rarity = roll(&mut h);
            let age = roll(&mut h);
            if reach <= 0.0 {
                continue;
            }
            let radius = 0.72 * reach.sqrt() * lerp(0.45, 1.0, rarity * rarity);
            let along = d.dot(wind);
            let across2 = (d.length_sq() - above * above - along * along).max(0.0);
            let far = (along * along + across2 * long * long).sqrt() / radius * fray;
            // Even the longest tongues end within the reach of the lattice.
            let inside = smoothstep(1.0, 0.80, far) * seen;
            if inside <= 0.0 {
                continue;
            }
            let spared = if burns { 0.9 * spared } else { 0.0 };
            out.open = out.open.max(inside * smoothstep(0.20, 0.06, age) * (1.0 - spared));
            out.young = out.young.max(inside * smoothstep(0.80, 0.30, age) * (1.0 - spared));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const EARTH_M: f32 = 6_371_000.0;

    /// Land whose altitude is `h(x, y)`, seen from 45° north.
    fn land(h: impl Fn(f32, f32) -> f32) -> (Land, i32) {
        let pixel_m = 20.0;
        let w = Window { level: 11, x0: 0, y0: 0, side: 64 };
        let heights: Vec<f32> = (0..64 * 64).map(|k| h((k % 64) as f32 * pixel_m, (k / 64) as f32 * pixel_m)).collect();
        let step = pixel_m / EARTH_M;
        // x grows eastwards, y northwards
        let dir = |x: i32, y: i32| Vec3::from_lat_lon(0.8 + y as f32 * step * 50.0, x as f32 * step * 50.0);
        (Land::new(&w, 11, &heights, pixel_m, dir), 32)
    }

    #[test]
    fn slopes_and_hollows_are_told_apart() {
        let (south, mid) = land(|_, y| 0.4 * y);
        let (north, _) = land(|_, y| 1000.0 - 0.4 * y);
        let (south, north) = (south.at(mid, mid), north.at(mid, mid));
        assert!(south.sun > 0.5 && north.sun < -0.5, "{south:?} {north:?}");
        assert!((south.slope - 0.4).abs() < 0.01 && south.rise.abs() < 0.05);
        let (valley, _) = land(|x, _| 0.3 * (x - 640.0).abs());
        let (ridge, _) = land(|x, _| 500.0 - 0.3 * (x - 640.0).abs());
        assert!(valley.at(mid, mid).rise < -0.4 && ridge.at(mid, mid).rise > 0.4);
    }

    #[test]
    fn trees_seek_water_in_dry_lands_and_warmth_in_cold_ones() {
        let shade = Lay { slope: 0.25, sun: -0.6, rise: -0.3 };
        let sunny = Lay { slope: 0.25, sun: 0.6, rise: 0.3 };
        assert!(shade.favor(15.0, 0.6) > sunny.favor(15.0, 0.6) + 0.2);
        assert!(sunny.favor(0.0, 1.6) > shade.favor(0.0, 1.6) + 0.2);
        assert!((shade.favor(20.0, 2.5) - sunny.favor(20.0, 2.5)).abs() < 0.1);
        let gully = Lay { slope: 0.7, sun: 0.0, rise: -0.6 };
        assert!(gully.favor(0.0, 1.6) < -0.4 && gully.favor(20.0, 2.5) > -0.2);
    }

    #[test]
    fn forests_are_a_mosaic_of_ages() {
        let share = |fire: f32| {
            let (mut open, mut young, mut n) = (0.0f32, 0.0f32, 0.0f32);
            for k in 0..60_000 {
                let (x, y) = ((k % 300) as f32, (k / 300) as f32);
                let d = Vec3::from_lat_lon(0.7 + y * 3e-5, 0.4 + x * 3e-5);
                let at = [d.x, d.y, d.z].map(f64::from);
                let s = stand(at, &[0.0; OCTAVES], EARTH_M, 4.0, d.tangent_basis().0, fire, 0.0);
                assert!((0.0..=1.0).contains(&s.open) && (0.0..=1.0).contains(&s.young));
                (open, young, n) = (open + s.open, young + s.young, n + 1.0);
            }
            (open / n, young / n)
        };
        let (rare, often) = (share(0.18), share(1.0));
        println!("rare {rare:?}, often {often:?}");
        assert!(often.0 > rare.0 && often.1 > rare.1);
        // Most of a forest stands, and most of what fell is growing back.
        assert!(rare.0 > 0.003 && often.0 < 0.25 && often.1 < 0.65 && often.1 > 2.0 * often.0);
    }
}
