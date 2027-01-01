//! Hills & mountain ranges that plate collisions raise, before anything wears them.

use crate::mouths::rolling;
use crate::refine::band_near;
use crate::rivers::ruggedness;
use std::array::from_fn;
use std::f32::consts::TAU;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::{TectonicState, WorldParams, WorldSeed};

/// What a point must tell of its region.
#[derive(Clone, Copy)]
pub struct Lie {
    pub elev_m: f32,
    /// Membership of a high mountain chain, in `[0, 1]`.
    pub alpine: f32,
    /// How recent & active the collision is, in `[0, 1]`.
    pub young: f32,
    /// Distance to the front of the collision (km): folds run parallel to it.
    pub belt_km: f32,
    pub jitter: f32,
    /// How hilly the region is, in `[0, 1]`.
    pub rolling: f32,
    pub warp: Vec3,
}

/// Relief raised by plate collisions before erosion, in meters around the regional altitude.
#[inline]
pub fn raised_m(noise: &Noise3D, dir: Vec3, lie: &Lie, nyquist: f32) -> f32 {
    let p = dir + lie.warp * 0.012;
    let swell = noise.fbm_band(p + Vec3::new(2.6, 5.3, 8.8), 4, 105.0, 2.1, 0.52, nyquist);
    let hills = swell * 420.0 * smoothstep(20.0, 1100.0, lie.elev_m) * lie.rolling;
    let mut raised = 0.0;
    if lie.alpine > 0.0 {
        let massif = noise.ridged_band(p, 4, 46.0, 2.15, 0.55, nyquist);
        // Layers of rock crumpled into parallel ranges in front of the collision.
        // They break, shift and die out along the way.
        let fold = (TAU * (lie.belt_km / FOLD_KM + 2.6 * lie.jitter + 1.1 * swell)).cos();
        // Closer together than the points of the simulation, they would only leave random bumps.
        let seen = smoothstep(FOLD_FREQ, 2.0 * FOLD_FREQ, nyquist);
        let folded = lie.young * smoothstep(-0.10, 0.30, lie.jitter + 0.8 * swell) * seen;
        let shape = (massif - 0.42) * 2.6 + swell + 0.32 * folded * fold;
        // Higher up, peaks stand no higher above their valleys: rock would not hold.
        raised = shape * (0.52 * lie.elev_m.min(2200.0) + 350.0);
    }
    lerp(hills, raised, lie.alpine).max(-0.68 * lie.elev_m)
}

/// Distance between folds, and what it makes on the unit sphere of the Earth (cycles per radian).
const FOLD_KM: f32 = 31.0;
const FOLD_FREQ: f32 = 6371.0 / FOLD_KM;

/// The same for the cells of the simulation.
pub struct Ranges {
    pub macro_: Noise3D,
    ridge: Noise3D,
}

impl Ranges {
    pub fn new(params: &WorldParams) -> Self {
        let seed = WorldSeed::from_str(&params.seed);
        // Those of the maps
        let noise = |name: &str| Noise3D::new(seed.stage_u64(name));
        Self { macro_: noise("lod_macro"), ridge: noise("lod_ridge") }
    }

    /// Bends of the ranges & how irregular they are, at eight points close to each other.
    pub fn lies(&self) -> impl FnMut(&[[f32; 8]; 3]) -> [(Vec3, f32); 8] + '_ {
        let mut warp = self.macro_.trio([Vec3::new(5.3, 1.1, 7.8), Vec3::new(1.9, 8.4, 3.2), Vec3::new(7.1, 3.6, 9.5)], 3, 10.5, 2.0, 0.5, f32::INFINITY);
        move |p| {
            let ([x, y, z], far) = (warp(p), [13.7, 2.9, 7.1]);
            let jitter = band_near(&self.macro_, &from_fn(|d| p[d].map(|c| c + far[d])), 4, 28.0, 2.1, 0.5, f32::INFINITY);
            from_fn(|k| (Vec3::new(x[k], y[k], z[k]), jitter[k]))
        }
    }

    /// At `dir`, in cell `i` whose region stands at `ground_m` & drops by `drop_m` over a cell of 60 km. The last one comes
    /// from `lies`.
    pub fn raised_m(&self, dir: Vec3, ground_m: f32, drop_m: f32, tec: &TectonicState, i: usize, nyquist: f32, (warp, jitter): (Vec3, f32)) -> f32 {
        let uplift_m = tec.orogeny_lift_m[i] + 0.72 * tec.paleo_relief_m[i];
        raised_m(&self.ridge, dir, &Lie {
            elev_m: ground_m,
            alpine: ruggedness(uplift_m, ground_m, drop_m),
            young: (tec.orogeny_lift_m[i] / 1800.0).min(1.0),
            belt_km: tec.belt_dist_km[i],
            jitter,
            rolling: rolling(drop_m),
            warp,
        }, nyquist)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refine::{eight, fine_mesh, wide_mesh, Refiner};

    #[test]
    fn cells_side_by_side_get_what_each_would_alone() {
        let (params, refiner) = (WorldParams::default(), Refiner::new(WorldSeed(5)));
        let ranges = Ranges::new(&params);
        let (wide, mesh) = (wide_mesh(), &fine_mesh().mesh);
        let mut lies = ranges.lies();
        for first in (0..mesh.cell_count() - 8).step_by(70_001) {
            let at = eight(|k| mesh.positions[first + k]);
            let (lies, hills) = (lies(&at), band_near(&ranges.ridge, &at, 4, 105.0, 2.1, 0.52, 400.0));
            for k in 0..8 {
                let p = mesh.positions[first + k];
                let warp = |x, y, z| ranges.macro_.fbm(p + Vec3::new(x, y, z), 3, 10.5, 2.0, 0.5);
                assert_eq!(lies[k], (Vec3::new(warp(5.3, 1.1, 7.8), warp(1.9, 8.4, 3.2), warp(7.1, 3.6, 9.5)), ranges.macro_.fbm(p + Vec3::new(13.7, 2.9, 7.1), 4, 28.0, 2.1, 0.5)));
                assert_eq!(hills[k], ranges.ridge.fbm_band(p, 4, 105.0, 2.1, 0.52, 400.0));
                assert_eq!(refiner.around(first + k), wide.smooth_weights(p, wide.nearest_cell(p)));
            }
        }
    }
}
