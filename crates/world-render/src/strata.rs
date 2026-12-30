//! Beds of rock under each point: which pile they belong to, how they are bent, and which one is bare.

use crate::mantle::Patches;
use crate::volcanoes::{Volcanic, VolcanoKind};
use std::f32::consts::TAU;
use world_core::math::{smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::rock::{bed_at, Blend, RockTables, SUITES};
use world_core::{Rock, Suite};

/// Distance between two folds of a mountain chain (km), as in [`crate::geology::uplift`].
const FOLD_KM: f32 = 31.0;

/// Bending of the beds that is smooth enough for the coarse grid (m). `coarse` is the highest
/// frequency it can hold.
pub fn bend_m(noise: &Noise3D, dir: Vec3, folding: f32, belt_km: f32, jitter: f32, coarse: f32) -> f32 {
    // Broad basins & swells; the pile also starts at another bed from one region to the next.
    let basin = noise.fbm_band(dir + Vec3::new(9.3, 3.8, 1.7), 3, 9.0, 2.1, 0.5, coarse) * 700.0;
    let swell = noise.fbm_band(dir + Vec3::new(2.6, 5.3, 8.8), 3, 105.0, 2.1, 0.52, coarse);
    let seen = ((coarse - 130.0) / 200.0).clamp(0.0, 1.0);
    let fold = (TAU * (belt_km / FOLD_KM + 2.6 * jitter + 1.1 * swell)).cos();
    basin + swell * 260.0 + fold * 850.0 * folding * folding * seen
}

/// Smaller folds & dips, seen in the walls of valleys (m).
#[inline]
pub fn crumple_m(noise: &Noise3D, dir: [f64; 3], folding: f32, nyquist: f32) -> f32 {
    // In double precision: steps of half a meter would weave a grid into the thinnest beds.
    let at = [dir[0] + 0.9, dir[1] + 6.2, dir[2] + 4.4];
    let (mut sum, mut freq, mut amp) = (0.0f32, 1100.0f32, 0.62f32);
    // From folds of 6 km down to those of 170 m
    for _ in 0..5 {
        let seen = ((nyquist - freq) / (0.5 * nyquist)).clamp(0.0, 1.0);
        if seen <= 0.0 {
            break;
        }
        sum += noise.fbm_fine(at, 1, f64::from(freq), 2.0, 0.5) * amp * seen;
        freq *= 2.4;
        amp *= 0.42;
    }
    sum * (110.0 + 640.0 * folding) + fault_m(noise, dir, folding, nyquist)
}

/// Shift of the beds between blocks of crust a km or so wide, parted by faults (m).
#[inline]
fn fault_m(noise: &Noise3D, dir: [f64; 3], folding: f32, nyquist: f32) -> f32 {
    const FREQ: f32 = 1700.0;
    let seen = ((nyquist - 4.0 * FREQ) / (8.0 * FREQ)).clamp(0.0, 1.0);
    if seen <= 0.0 {
        return 0.0;
    }
    let field = noise.fbm_fine([dir[0] + 3.4, dir[1] + 1.8, dir[2] + 7.7], 2, f64::from(FREQ), 2.7, 0.22);
    let block = (field * 4.0).floor() as i32;
    let throw = (block.wrapping_mul(0x2C1B_3C6D) as u32 >> 16) as f32 / 65_536.0 - 0.5;
    throw * (26.0 + 90.0 * folding) * seen
}

/// Main pile of a place. The ocean floor never shows on land unless nothing else does.
#[inline]
pub fn suite_of(shares: &[f32; SUITES], land: bool, volcano: &Volcanic) -> Suite {
    if land && volcano.buried > 0.5 {
        return match volcano.kind {
            Some(VolcanoKind::Shield | VolcanoKind::CinderField) => Suite::FloodBasalt,
            _ => Suite::VolcanicArc,
        };
    }
    let mut best = (Suite::OceanFloor, 1e-4);
    for s in Suite::ALL {
        let share = shares[s as usize] * if land && s == Suite::OceanFloor { 0.05 } else { 1.0 };
        if share > best.1 {
            best = (s, share);
        }
    }
    best.0
}

/// Color of a rock after years in the open. The catalog gives fresh breaks, which reflect up to 60 % of
/// the light. Typical weathered granite & gneiss send back 15 to 25 % of it, schists 12 to 20 %,
/// limestones 25 to 35 % and basalts 6 to 9 %.
#[inline]
pub fn weathered(fresh: [f32; 3]) -> [f32; 3] {
    let light = 0.299 * fresh[0] + 0.587 * fresh[1] + 0.114 * fresh[2];
    let dulled = 28.0 + 0.62 * light;
    fresh.map(|v| (v * dulled / light.max(1.0)).clamp(0.0, 255.0))
}

/// What is bare at one point.
#[derive(Clone, Copy, Debug, Default)]
pub struct Exposure {
    pub suite: Suite,
    /// Depth of the ground in the pile (m).
    pub depth_m: f32,
    /// Loose deposits or fresh lava hiding the beds.
    pub cover: Option<Rock>,
    /// Share of thick, pure limestone in place of the beds, in `[0, 1]`: towers of karst only stand
    /// where no shale or marl stops the water.
    pub massive: f32,
    /// How far down it goes (m).
    pub massive_m: f32,
}

/// Limestone of the towers under a plain (m).
const KARST_ROOT_M: f32 = 260.0;
/// Its bare faces, grayed by rain.
const KARST_COLOR: [f32; 3] = [182.0, 178.0, 166.0];

impl Exposure {
    /// Turns the ground into massive limestone where `karst` towers stand, `elev_m` above the sea.
    pub fn with_karst(mut self, karst: f32, elev_m: f32) -> Self {
        if karst > 0.0 && elev_m > 0.0 {
            self.massive = smoothstep(0.02, 0.25, karst);
            self.massive_m = if self.massive > 0.5 { elev_m + KARST_ROOT_M } else { 0.0 };
        }
        self
    }

    /// Bed at a depth below the ground (m); `None` under the last one.
    pub fn bed_below(&self, below_m: f32) -> Option<Rock> {
        if below_m < self.massive_m {
            return Some(Rock::Limestone);
        }
        bed_at(self.suite, self.depth_m + below_m)
    }

    /// How clearly beds show in its walls, in `[0, 1]`.
    pub fn bedding(&self) -> f32 {
        self.suite.bedding() * (1.0 - 0.75 * self.massive)
    }

    pub fn bedrock(&self) -> Rock {
        self.bed_below(0.0).unwrap_or(Rock::Gneiss)
    }

    /// Main rock within `span_m`: rubble & soil of gentle ground mix the beds they come from.
    pub fn main_rock(&self, span_m: f32) -> Rock {
        if let Some(cover) = self.cover {
            return cover;
        }
        let at: [Rock; 7] = std::array::from_fn(|k| self.bed_below((k as f32 / 6.0 - 0.5) * span_m).unwrap_or(Rock::Gneiss));
        *at.iter().max_by_key(|r| at.iter().filter(|o| o == r).count()).unwrap()
    }

    pub fn rock(&self) -> Rock {
        self.cover.unwrap_or_else(|| self.bedrock())
    }

    /// Mean of the beds crossed by a height of `span_m`.
    pub fn blend(&self, span_m: f32) -> Blend {
        let mut b = RockTables::get().blend(self.suite, self.depth_m, span_m);
        if self.massive > 0.0 {
            let (info, t) = (Rock::Limestone.info(), self.massive);
            b.color = [0, 1, 2].map(|k| b.color[k] + (KARST_COLOR[k] - b.color[k]) * t);
            b.erodibility += (info.erodibility - b.erodibility) * t;
            b.talus += (info.talus - b.talus) * t;
        }
        b
    }

    /// Color of a bare face, weathered by its climate. `span_m` is the height that a pixel covers, `steep` its slope.
    pub fn face_color(&self, span_m: f32, steep: f32, moisture: f32, temp_c: f32, p: &Patches) -> [f32; 3] {
        let mix = |c: [f32; 3], to: [f32; 3], t: f32| [0, 1, 2].map(|k| c[k] + (to[k] - c[k]) * t);
        let light = |c: [f32; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        let tinted = |c: [f32; 3], hue: [f32; 3]| hue.map(|v| v * light(c) / light(hue));
        let beds = self.bedding();
        let wall = smoothstep(0.7, 1.4, steep);

        // Beds are hinted, not painted: the same dust, rust & lichens cover them all, more in some places than in
        // others. Sediments still tell their strongest beds; crystalline rocks hardly change.
        let shown = (0.16 + 0.40 * beds) * (1.0 + 0.5 * p.scar - 0.4 * p.zone).clamp(0.4, 1.4);
        let (near, around) = (self.blend(span_m.max(46.0 - 30.0 * beds)).color, self.blend(560.0).color);
        let fresh = mix(around, near, shown);
        let mut c = weathered(fresh);
        let desert = (1.0 - smoothstep(0.14, 0.34, moisture)) * smoothstep(4.0, 16.0, temp_c);
        let gray = tinted(c, [130.0, 127.0, 121.0]);
        c = mix(c, mix(gray, [112.0, 109.0, 104.0], 0.35), (0.42 + 0.26 * p.zone) * (1.0 - 0.55 * desert));

        // Iron rusts where water seeps out, on walls above all; elsewhere a dark crust grows.
        let iron = smoothstep(0.15, 0.95, p.rust) * (0.40 + 0.60 * wall);
        c = mix(c, tinted(c, [162.0, 127.0, 95.0]), 0.60 * iron);
        let crust = smoothstep(0.15, 0.95, -p.rust);
        c = c.map(|v| v * (1.0 + 0.10 * p.zone - 0.24 * crust));
        // Slabs that fell not long ago leave pale scars.
        let scar = smoothstep(0.42, 0.56, p.scar) * wall;
        c = mix(c, mix(weathered(fresh), fresh, 0.30), 0.60 * scar);

        // Iron rusts under the sun of deserts, lichens & moss darken the rocks of wet lands.
        c = mix(c, [178.0, 108.0, 72.0], 0.24 * desert);
        // Black & gray lichens coat the walls of high mountains, where nothing else grows.
        let lichen = smoothstep(0.18, 0.45, moisture) * (1.0 - smoothstep(3.0, 9.0, temp_c));
        c = mix(c, [72.0, 73.0, 68.0], 0.15 * lichen);
        let moss = smoothstep(0.45, 0.85, moisture) * smoothstep(-2.0, 8.0, temp_c);
        c = mix(c, [82.0, 90.0, 70.0], 0.24 * moss * (1.0 - 0.5 * wall));
        // Water runs down from the ledges, always at the same places, and leaves black streaks.
        let streak = smoothstep(0.12, 0.45, p.streak + 0.25 * p.zone) * wall * smoothstep(0.10, 0.40, moisture);
        c.map(|v| (v * (1.0 - 0.26 * streak)).clamp(0.0, 255.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Share of sunlight that a displayed color stands for.
    fn albedo(c: [f32; 3]) -> f32 {
        let linear = |v: f32| if v <= 10.3 { v / 3294.6 } else { ((v / 255.0 + 0.055) / 1.055).powf(2.4) };
        0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
    }

    #[test]
    fn weathered_rocks_reflect_as_much_light_as_real_ones() {
        let of = |r: Rock| albedo(weathered(r.info().color.map(f32::from)));
        for (rock, low, high) in [
            (Rock::Granite, 0.15, 0.27),
            (Rock::Gneiss, 0.13, 0.25),
            (Rock::Schist, 0.11, 0.21),
            (Rock::Slate, 0.06, 0.14),
            (Rock::Limestone, 0.24, 0.36),
            (Rock::Dolomite, 0.24, 0.36),
            (Rock::Marble, 0.30, 0.42),
            (Rock::Basalt, 0.05, 0.10),
        ] {
            assert!((low..high).contains(&of(rock)), "{rock:?} reflects {:.2}", of(rock));
        }
        assert!(of(Rock::Chalk) > of(Rock::Limestone) && of(Rock::Limestone) > of(Rock::Granite));
    }
}
