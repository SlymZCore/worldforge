//! From the cells of ~60 km to those of ~10 km.
//!
//! Plates, winds & currents are the work of forces that act over hundreds of km: they are simulated on the mesh of
//! level 7. Relief, coasts, rivers, lakes, local rain, soils & plants are not: they are simulated on the mesh that cuts
//! its edges in [`FINE_CUTS`]. This hands over from one to the other.
//!
//! The ground that the maps used to draw between the cells of 60 km, by noise alone, is where the finer simulation
//! starts from: same continents, same bays & ranges, but rain now runs down them. The maps only add what is still finer.

use crate::mouths::Coast;
use crate::ranges;
use crate::tectonics::STEP_MYR;
use crate::{archipelago, drawing};
use rayon::prelude::*;
use std::sync::Arc;
use world_core::math::{smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::sketch::Sketch;
use world_core::sphere::FINE_CUTS;
use world_core::{
    AtmoOceanState, ClimateState, ElevationState, SphereMesh, TectonicState, WorldParams, WorldSeed, YearCycle,
};
use crate::ocean::OceanState;

/// Distance between the cells of level 7, rounded down (radians). What is counted in cells, but has a size of its own
/// on a planet, never shrinks below this many of them.
pub const BROAD_RAD: f32 = 0.0094;

/// The sketch of a drawn world before any drift: its coasts are then as precise as they were drawn.
fn undrifted<'a>(params: &'a WorldParams, coarse: &TectonicState) -> Option<&'a Sketch> {
    params.sketch.as_ref().filter(|_| !coarse.shore_km.is_empty() && params.tectonics.drift_myr < 0.5 * STEP_MYR)
}

/// The two meshes, and the way from one to the other.
pub struct Refiner {
    from: Arc<SphereMesh>,
    to: Arc<SphereMesh>,
    /// Cell of `from` closest to each one of `to`, and the same once limits wind instead of following cells.
    near: Vec<u32>,
    wound: Vec<u32>,
}

impl Refiner {
    pub fn new(from: Arc<SphereMesh>, to: Arc<SphereMesh>, seed: WorldSeed) -> Self {
        let noise = Noise3D::new(seed.stage_u64("lod_macro"));
        // Half a cell of `from` at most, at every scale that `to` can hold
        let wind = |p: Vec3| {
            let shift = |o: Vec3| noise.fbm_band(p + o, 6, 22.0, 2.15, 0.62, 0.6 / to.avg_edge_rad);
            let shift = Vec3::new(shift(Vec3::new(4.1, 8.3, 2.7)), shift(Vec3::new(9.2, 1.5, 6.4)), shift(Vec3::new(2.8, 5.9, 11.1)));
            (p + shift * (2.4 * from.avg_edge_rad)).normalize()
        };
        const RUN: usize = 4096;
        let mut near = vec![0u32; to.cell_count()];
        let mut wound = near.clone();
        near.par_chunks_mut(RUN).zip(wound.par_chunks_mut(RUN)).enumerate().for_each(|(k, (near, wound))| {
            let mut last = from.nearest_cell(to.positions[k * RUN]);
            for (i, (near, wound)) in near.iter_mut().zip(wound).enumerate() {
                let p = to.positions[k * RUN + i];
                last = from.nearest_cell_from(p, last);
                *near = last as u32;
                *wound = from.nearest_cell_from(wind(p), last) as u32;
            }
        });
        Self { from, to, near, wound }
    }

    /// Weights of the cells of `from` around cell `i` of `to`.
    #[inline]
    fn around(&self, i: usize) -> [(usize, f32); 7] {
        self.from.smooth_weights(self.to.positions[i], self.near[i] as usize)
    }

    fn each<T: Send>(&self, f: impl Fn(usize) -> T + Sync + Send) -> Vec<T> {
        (0..self.to.cell_count()).into_par_iter().map(f).collect()
    }

    /// A field that varies smoothly.
    fn blend(&self, v: &[f32]) -> Vec<f32> {
        self.each(|i| self.around(i).iter().map(|&(c, w)| v[c] * w).sum())
    }

    /// The same along the ground.
    fn blend_flow(&self, v: &[Vec3]) -> Vec<Vec3> {
        self.each(|i| {
            let (p, flow) = (self.to.positions[i], self.around(i).iter().fold(Vec3::ZERO, |sum, &(c, w)| sum + v[c] * w));
            flow - p * flow.dot(p)
        })
    }

    /// A kind, whose limits wind.
    fn pick<T: Copy + Send + Sync>(&self, v: &[T]) -> Vec<T> {
        self.each(|i| v[self.wound[i] as usize])
    }

    /// Mean over the cells of `to` closest to each one of `from`.
    fn mean(&self, v: impl Fn(usize) -> f32) -> Vec<f32> {
        let mut sum = vec![(0.0f64, 0.0f64); self.from.cell_count()];
        for (i, &c) in self.near.iter().enumerate() {
            let (s, area) = &mut sum[c as usize];
            *s += f64::from(v(i) * self.to.areas[i]);
            *area += f64::from(self.to.areas[i]);
        }
        sum.into_iter().map(|(s, area)| (s / area) as f32).collect()
    }

    /// Crust & plates. What only the work of plates needs stays behind, and is empty here.
    pub fn tectonics(&self, params: &WorldParams, tec: &TectonicState) -> TectonicState {
        let mut orogeny_lift_m = self.blend(&tec.orogeny_lift_m);
        if let Some(sketch) = undrifted(params, tec) {
            // Islands are as rugged as their summits are high, however small.
            let seed = WorldSeed::from_str(&params.seed);
            let isles = drawing::isles(&self.from, seed, sketch);
            let of = archipelago::isle_of(&self.to, seed, &isles, 6.0, |_| true);
            orogeny_lift_m.iter_mut().zip(&of).filter(|(_, of)| **of != archipelago::NO_ISLE).for_each(|(lift, &of)| {
                *lift = 1800.0 * smoothstep(400.0, 1500.0, isles[of as usize].summit_m);
            });
        }
        TectonicState {
            plate_id: self.pick(&tec.plate_id),
            is_continental: self.pick(&tec.is_continental),
            crust_thickness_km: self.blend(&tec.crust_thickness_km),
            crust_density: Vec::new(),
            crust_age_myr: self.blend(&tec.crust_age_myr),
            crust_age: self.blend(&tec.crust_age),
            boundary_type: self.pick(&tec.boundary_type),
            boundary_stress: self.blend(&tec.boundary_stress),
            shear_stress: self.blend(&tec.shear_stress),
            trench_depth_m: self.blend(&tec.trench_depth_m),
            orogeny_lift_m,
            paleo_relief_m: self.blend(&tec.paleo_relief_m),
            belt_dist_km: self.blend(&tec.belt_dist_km.iter().map(|d| d.min(3000.0)).collect::<Vec<_>>()),
            boundary_cell: Vec::new(),
            subducting: self.pick(&tec.subducting),
            hotspot_lift_m: self.blend(&tec.hotspot_lift_m),
            swell_m: Vec::new(),
            plume_volcanoes: tec.plume_volcanoes.clone(),
            shore_km: Vec::new(),
            plate_velocity: Vec::new(),
            plate_count: tec.plate_count,
        }
    }

    /// Relief before erosion: that of the cells of 60 km, with the gulfs, bays & ranges that fit between them.
    /// `tec` is the crust of this mesh, `coarse` that of the other one.
    pub fn relief(&self, params: &WorldParams, tec: &TectonicState, coarse: &TectonicState, raw: &ElevationState) -> ElevationState {
        let coast = Coast::new(&self.from, &raw.elevation_m, params);
        let ranges = ranges::Ranges::new(params);
        let knolls = Noise3D::new(WorldSeed::from_str(&params.seed).stage_u64("fine_knolls"));
        let limit = held_freq(self.to.avg_edge_rad);
        let mut h = self.each(|i| {
            let p = self.to.positions[i];
            let ground_m = coast.wide_m(&self.from, p, self.near[i] as usize, limit);
            if ground_m <= 0.0 {
                return ground_m;
            }
            let drop_m = self.around(i).iter().map(|&(c, w)| coast.drop_m(c) * w).sum::<f32>();
            // On an even plain, rivers would run straight on along the rows of cells.
            let uneven_m = (110.0 + 0.6 * drop_m.min(1000.0)) * knolls.fbm_band(p, 4, 70.0, 2.0, 0.65, limit) * smoothstep(0.0, 120.0, ground_m);
            (ground_m + uneven_m + ranges.raised_m(p, ground_m, drop_m, tec, i, limit)).max(1.0)
        });
        if let Some(sketch) = undrifted(params, coarse) {
            let seed = WorldSeed::from_str(&params.seed);
            let held_km = self.blend(&coarse.shore_km);
            let isles = drawing::isles(&self.from, seed, sketch);
            let (mut shore_km, of) = drawing::fine_shore(&self.to, seed, sketch, &isles);
            // Mountains born in the sea may rise out of it, see `TectonicSim`.
            shore_km.par_iter_mut().enumerate().filter(|(_, km)| **km < 0.0).for_each(|(i, km)| {
                if self.around(i).iter().any(|&(c, w)| w > 0.0 && coarse.shore_km[c] == 0.0) {
                    *km = 0.0;
                }
            });
            drawing::hold_coast(&self.to, &Noise3D::new(seed.stage_u64("elev_detail")), &shore_km, &held_km, &tec.hotspot_lift_m, &mut h);
            archipelago::raise_isles(&self.to, seed, &isles, &of, &shore_km, &tec.hotspot_lift_m, &mut h);
            smooth_floor(&self.to, &mut h);
        }
        drain_puddles(&self.to, &mut h);
        fill_hollows(&self.to, &mut h);
        let max_land = h.iter().copied().fold(1.0f32, f32::max);
        ElevationState { land_norm: h.iter().map(|&e| (e / max_land).clamp(0.0, 1.0)).collect(), elevation_m: h, sea_level_offset_m: raw.sea_level_offset_m }
    }

    /// Climate over the relief `h`, from that worked out over the relief `coarse_h` of the cells of 60 km. It cools
    /// down with altitude; slopes that face the wind get more rain, the others less.
    pub fn climate(&self, params: &WorldParams, climate: &ClimateState, wind: &[Vec3], coarse_h: &[f32], h: &[f32]) -> ClimateState {
        let lapse = params.climate.lapse_rate_c_per_km / 1000.0;
        let at_sea_level: Vec<f32> = climate.temperature_c.iter().zip(coarse_h).map(|(t, h)| t + lapse * h.max(0.0)).collect();
        let rain = self.windward(params, wind, h);
        // The rain of a whole region does not change.
        let usual = self.mean(|i| rain[i]);
        let mut temperature_c = self.blend(&at_sea_level);
        temperature_c.par_iter_mut().zip(h).for_each(|(t, h)| *t -= lapse * h.max(0.0));
        ClimateState {
            temperature_c,
            moisture: self.each(|i| {
                let (mut moisture, mut mean) = (0.0f32, 0.0f32);
                for (c, w) in self.around(i) {
                    moisture += climate.moisture[c] * w;
                    mean += usual[c] * w;
                }
                (moisture * (1.0 + rain[i] - mean)).clamp(0.0, 1.0)
            }),
            thermal_range_c: self.blend(&climate.thermal_range_c),
            cycle: if climate.cycle.is_empty() { Vec::new() } else { self.each(|i| YearCycle::blend(self.around(i).iter().map(|&(c, w)| (climate.cycle[c], w)))) },
        }
    }

    /// How much more humid each cell is than its region because the wind climbs there, or less where it comes down.
    fn windward(&self, params: &WorldParams, wind: &[Vec3], h: &[f32]) -> Vec<f32> {
        /// Largest change, for slopes that a steady wind climbs at more than ~0.1 m/s
        const SHARE: f32 = 0.22;
        let mesh = &*self.to;
        let mut ground: Vec<f32> = h.par_iter().map(|h| h.max(0.0)).collect();
        crate::tectonics::smooth_field(mesh, &mut ground, 2);
        let radius_m = params.planet.radius_km * 1000.0;
        let strength = SHARE * params.atmosphere.orographic_strength.min(1.5);
        let mut out = self.each(|i| {
            if h[i] <= 0.0 {
                return 0.0;
            }
            let nbs = mesh.neighbors_of(i);
            let slope = nbs.iter().fold(Vec3::ZERO, |sum, &nb| {
                let way = mesh.positions[nb as usize] - mesh.positions[i];
                sum + way * ((ground[nb as usize] - ground[i]) / way.length_sq())
            }) * (2.0 / nbs.len() as f32 / radius_m);
            let blows = self.around(i).iter().fold(Vec3::ZERO, |sum, &(c, w)| sum + wind[c] * w);
            strength * (11.0 * blows.dot(slope)).tanh() * smoothstep(30.0, 500.0, ground[i])
        });
        crate::tectonics::smooth_field(mesh, &mut out, 1);
        out
    }

    pub fn air(&self, air: &AtmoOceanState) -> AtmoOceanState {
        AtmoOceanState {
            wind_vec: self.blend_flow(&air.wind_vec),
            wind_speed_ms: self.blend(&air.wind_speed_ms),
            pressure_hpa: self.blend(&air.pressure_hpa),
            wind_zone: self.pick(&air.wind_zone),
            itcz_weight: Vec::new(),
            orographic_precip: self.blend(&air.orographic_precip),
            advected_moisture: Vec::new(),
            wind_temp_advection_c: Vec::new(),
            ocean_temp_anomaly_c: self.blend(&air.ocean_temp_anomaly_c),
            coastal_fog: self.blend(&air.coastal_fog),
        }
    }

    /// Currents & what they carry, from the sea cells around only.
    pub fn ocean(&self, ocean: &OceanState, coarse_h: &[f32], h: &[f32]) -> OceanState {
        let at_sea = |i: usize| {
            let mut around = self.around(i);
            let sum: f32 = around.iter().filter(|(c, _)| coarse_h[*c] <= 0.0).map(|a| a.1).sum();
            for (c, w) in &mut around {
                *w = if h[i] > 0.0 || coarse_h[*c] > 0.0 { 0.0 } else { *w / sum.max(1e-6) };
            }
            around
        };
        let mean = |v: &[f32]| self.each(|i| at_sea(i).iter().map(|&(c, w)| v[c] * w).sum());
        OceanState {
            current: self.each(|i| {
                let (p, v) = (self.to.positions[i], at_sea(i).iter().fold(Vec3::ZERO, |sum, &(c, w)| sum + ocean.current[c] * w));
                v - p * v.dot(p)
            }),
            heat_anomaly_c: mean(&ocean.heat_anomaly_c),
            upwelling: mean(&ocean.upwelling),
        }
    }
}

/// Finest waves that a mesh holds (cycles per radian): from half of this on, they fade out of its relief, and
/// the maps add what is missing. 0 for the meshes whose relief holds none of the noise of the maps.
pub fn held_freq(cell_rad: f32) -> f32 {
    if cell_rad < BROAD_RAD { 0.63 / cell_rad } else { 0.0 }
}

/// Evens out the sea floor beside coasts that were moved, whose shelves would end in stairs of cells.
fn smooth_floor(mesh: &SphereMesh, h: &mut Vec<f32>) {
    for _ in 0..4 {
        *h = (0..h.len())
            .into_par_iter()
            .map(|i| {
                if h[i] > 0.0 {
                    return h[i];
                }
                let (mut sum, mut count) = (2.0 * h[i], 2.0);
                for &nb in mesh.neighbors_of(i).iter().filter(|&&nb| h[nb as usize] <= 0.0) {
                    (sum, count) = (sum + h[nb as usize], count + 1.0);
                }
                (sum / count).min(-1.0)
            })
            .collect();
    }
}

/// Rivers fill the hollows between hills with sediment, up to the pass water leaves by: only the deepest keep a lake.
fn fill_hollows(mesh: &SphereMesh, h: &mut [f32]) {
    const SEDIMENT_M: f32 = 60.0;
    let filled = crate::erosion::route_drainage(mesh, h, &[]).filled;
    h.par_iter_mut().zip(filled).filter(|(h, _)| **h > 0.0).for_each(|(h, full)| {
        let depth = full - *h;
        // A trace of the relief tells water where to go.
        *h = full - 0.5 * (depth - SEDIMENT_M).max(0.0) - 0.04 * depth.min(SEDIMENT_M);
    });
}

/// Largest drop between the regions of ~60 km around each cell of a fine mesh (m): what tells hills from plains there.
pub fn regional_drops(mesh: &SphereMesh, h: &[f32]) -> Vec<f32> {
    // Spread as heat would, altitudes average over about a cell of 60 km.
    let mut ground = h.to_vec();
    crate::tectonics::smooth_field(mesh, &mut ground, (FINE_CUTS * FINE_CUTS / 4) as usize);
    let reach = BROAD_RAD / mesh.avg_edge_rad;
    let mut drops: Vec<f32> = (0..h.len())
        .into_par_iter()
        .map(|i| {
            // Six ways out, straight on from each neighbor
            let p = mesh.positions[i];
            mesh.neighbors_of(i).iter().map(|&nb| {
                let way = mesh.positions[nb as usize] - p;
                let far = mesh.nearest_cell_from((p + way * reach).normalize(), nb as usize);
                (ground[far] - ground[i]).abs()
            }).fold(0.0, f32::max)
        })
        .collect();
    crate::tectonics::smooth_field(mesh, &mut drops, 3);
    drops
}

/// Waters cut off from the ocean become low country, as in `pools`; rivers & `lakes` do the rest.
fn drain_puddles(mesh: &SphereMesh, h: &mut [f32]) {
    /// As a share of the planet (~250 000 km2 on Earth)
    const OWN_SEA: f32 = 0.0005;
    let cut_off = crate::continents::small_patches(mesh, |i| (h[i] <= 0.0) as u16, OWN_SEA);
    for i in cut_off {
        if h[i] <= 0.0 {
            h[i] = 3.0 + 20.0 * (h[i] / 150.0).exp();
        }
    }
}
