//! From the cells of ~60 km to those of ~10 km.
//!
//! Plates, winds & currents are the work of forces that act over hundreds of km: they are simulated on the mesh of
//! level 7. Relief, coasts, rivers, lakes, local rain, soils & plants are not: they are simulated on the mesh that cuts
//! its edges in [`FINE_CUTS`]. This hands over from one to the other.
//!
//! The ground that the maps used to draw between the cells of 60 km, by noise alone, is where the finer simulation
//! starts from: same continents, same bays & ranges, but rain now runs down them. The maps only add what is still finer.

use crate::archipelago::{self, Isle};
use crate::mouths::{cove_m, gulf_m, held_share, octaves, Coast, COVES, GULFS};
use crate::ocean::OceanState;
use crate::sweeps::sweep;
use crate::tectonics::STEP_MYR;
use crate::{drawing, ranges};
use rayon::prelude::*;
use std::array::from_fn;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use world_core::math::{smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::sphere::{share_out, FINE_CUTS, RUN};
use world_core::{
    AtmoOceanState, ClimateState, ElevationState, SphereMesh, TectonicState, WorldParams, WorldSeed, YearCycle,
};

/// Distance between the cells of level 7, rounded down (radians). What is counted in cells, but has a size of its own
/// on a planet, never shrinks below this many of them.
pub const BROAD_RAD: f32 = 0.0094;

/// The mesh of level 7, which carries plates, winds & currents. It is the same for all worlds.
pub fn wide_mesh() -> &'static Arc<SphereMesh> {
    static MESH: OnceLock<Arc<SphereMesh>> = OnceLock::new();
    MESH.get_or_init(|| Arc::new(SphereMesh::generate(7)))
}

/// The finest mesh, what it takes to go there from `wide_mesh`. Worlds share it too: a program that calls this from a
/// thread of its own when it starts spares the first one a wait.
pub fn fine_mesh() -> &'static Finer {
    static FINER: OnceLock<Finer> = OnceLock::new();
    // No `rayon` here: its threads may be waiting for this.
    FINER.get_or_init(|| Finer::new(wide_mesh()))
}

pub struct Finer {
    pub mesh: Arc<SphereMesh>,
    /// Cell of `wide_mesh` closest to each one, and the longest distance between the two (radians).
    pub near: Vec<u32>,
    pub far: f32,
    /// The other way round: those closest to cell `c` are `own[start[c]..start[c + 1]]`, in order.
    start: Vec<u32>,
    own: Vec<u32>,
    rings: Vec<Ring>,
}

/// A cell of `wide_mesh` & its neighbors. Places left are too far from anything to count.
struct Ring {
    cells: [u32; 8],
    at: [[f32; 8]; 3],
}

impl Finer {
    fn new(from: &SphereMesh) -> Self {
        let mesh = Arc::new(from.cut(FINE_CUTS));
        let (mut near, far) = (vec![0u32; mesh.cell_count()], Mutex::new(0.0f32));
        share_out(near.chunks_mut(RUN).zip(mesh.positions.chunks(RUN)), |(near, positions)| {
            let (mut last, mut furthest) = (from.nearest_cell(positions[0]), 0.0f32);
            for (near, &p) in near.iter_mut().zip(positions) {
                last = from.nearest_cell_from(p, last);
                *near = last as u32;
                furthest = furthest.max((from.positions[last] - p).length());
            }
            let mut far = far.lock().unwrap();
            *far = far.max(furthest);
        });
        let far = far.into_inner().unwrap();
        let mut start = vec![0u32; from.cell_count() + 1];
        near.iter().for_each(|&c| start[c as usize + 1] += 1);
        (1..start.len()).for_each(|c| start[c] += start[c - 1]);
        let (mut own, mut next) = (vec![0u32; near.len()], start.clone());
        for (i, &c) in near.iter().enumerate() {
            own[next[c as usize] as usize] = i as u32;
            next[c as usize] += 1;
        }
        let rings = (0..from.cell_count()).map(|c| {
            let cells: Vec<usize> = std::iter::once(c).chain(from.neighbors_of(c).iter().map(|&nb| nb as usize)).collect();
            let at = |k: usize| cells.get(k).map_or([9.0; 3], |&c| { let p = from.positions[c]; [p.x, p.y, p.z] });
            Ring { cells: from_fn(|k| *cells.get(k).unwrap_or(&c) as u32), at: from_fn(|d| from_fn(|k| at(k)[d])) }
        }).collect();
        Self { mesh, near, far, start, own, rings }
    }
}

/// The two meshes, and the way from one to the other.
pub struct Refiner {
    from: &'static SphereMesh,
    to: &'static SphereMesh,
    finer: &'static Finer,
    /// Cell of `from` closest to each one of `to`, once limits wind instead of following cells.
    wound: Vec<u32>,
}

impl Refiner {
    pub fn new(seed: WorldSeed) -> Self {
        let (from, finer) = (&**wide_mesh(), fine_mesh());
        let to = &*finer.mesh;
        let noise = Noise3D::new(seed.stage_u64("lod_macro"));
        let mut wound = vec![0u32; to.cell_count()];
        wound.par_chunks_mut(RUN).enumerate().for_each(|(run, wound)| {
            // Half a cell of `from` at most, at every scale that `to` can hold
            let apart = [Vec3::new(4.1, 8.3, 2.7), Vec3::new(9.2, 1.5, 6.4), Vec3::new(2.8, 5.9, 11.1)];
            let mut wind = noise.trio(apart, 6, 22.0, 2.15, 0.62, 0.6 / to.avg_edge_rad);
            for (first, wound) in (run * RUN..).step_by(8).zip(wound.chunks_mut(8)) {
                let [x, y, z] = wind(&eight(|k| to.positions[first + k.min(wound.len() - 1)]));
                for (k, wound) in wound.iter_mut().enumerate() {
                    let p = to.positions[first + k] + Vec3::new(x[k], y[k], z[k]) * (2.4 * from.avg_edge_rad);
                    *wound = from.nearest_cell_from(p.normalize(), finer.near[first + k] as usize) as u32;
                }
            }
        });
        Self { from, to, finer, wound }
    }

    /// As `SphereMesh::smooth_weights`: cells of `from` around cell `i` of `to` & their weights.
    #[inline]
    pub fn around(&self, i: usize) -> [(usize, f32); 7] {
        let (p, ring) = (self.to.positions[i], &self.finer.rings[self.finer.near[i] as usize]);
        let reach = 1.10 * self.from.avg_edge_rad;
        let inv = 1.0 / (reach * reach);
        let weights: [f32; 8] = from_fn(|k| {
            let d = Vec3::new(ring.at[0][k] - p.x, ring.at[1][k] - p.y, ring.at[2][k] - p.z);
            let near = (1.0 - d.length_sq() * inv).max(0.0);
            near * near
        });
        let inv = 1.0 / weights[1..7].iter().fold(weights[0], |sum, w| sum + w).max(1e-9);
        from_fn(|k| (ring.cells[k] as usize, weights[k] * inv))
    }

    fn each<T: Send>(&self, f: impl Fn(usize) -> T + Sync + Send) -> Vec<T> {
        (0..self.to.cell_count()).into_par_iter().map(f).collect()
    }

    /// `f` of each cell of `to`: the first part in a list, each of the numbers in another one.
    fn lists<T: Copy + Send, const K: usize, const S: usize>(&self, f: impl Fn(usize) -> (T, [[f32; K]; S]) + Sync) -> (Vec<T>, [[Vec<f32>; K]; S]) {
        let n = self.to.cell_count();
        let (mut first, mut numbers) = (Vec::with_capacity(n), from_fn(|_| from_fn(|_| Vec::with_capacity(n))));
        let all: &mut [[Vec<f32>; K]; S] = &mut numbers;
        let mut pieces = all.each_mut().map(|all| all.each_mut().map(|v| v.spare_capacity_mut()[..n].chunks_mut(RUN)));
        let runs: Vec<_> = first.spare_capacity_mut()[..n].chunks_mut(RUN).map(|first| (first, pieces.each_mut().map(|p| p.each_mut().map(|p| p.next().unwrap())))).collect();
        runs.into_par_iter().enumerate().for_each(|(run, (first, mut numbers))| {
            for (k, first) in first.iter_mut().enumerate() {
                let (own, values) = f(run * RUN + k);
                first.write(own);
                numbers.iter_mut().flatten().zip(values.iter().flatten()).for_each(|(list, v)| { list[k].write(*v); });
            }
        });
        // SAFETY: the loop above has written the first `n` of each.
        unsafe {
            first.set_len(n);
            numbers.iter_mut().flatten().for_each(|v| v.set_len(n));
        }
        (first, numbers)
    }

    /// Values of each cell of `from` side by side, for `mix`.
    fn rows<T: Send>(&self, row: impl Fn(usize) -> T + Sync + Send) -> Vec<T> {
        (0..self.from.cell_count()).into_par_iter().map(row).collect()
    }

    /// Weighted sums of these values.
    #[inline]
    fn mix<const K: usize, const S: usize>(rows: &[[[f32; K]; S]], around: [(usize, f32); 7]) -> [[f32; K]; S] {
        // As `Iterator::sum`
        let mut sums = [[-0.0f32; K]; S];
        for (c, w) in around {
            for (sums, row) in sums.iter_mut().zip(&rows[c]) {
                sums.iter_mut().zip(row).for_each(|(sum, v)| *sum += v * w);
            }
        }
        sums
    }

    /// Fields that vary smoothly. Their weights cost more than all the rest: they serve for all fields at once.
    fn blend<const K: usize>(&self, fields: [&[f32]; K]) -> [Vec<f32>; K] {
        let rows = self.rows(|c| [fields.map(|v| v[c])]);
        let [blends] = self.lists(|i| ((), Self::mix(&rows, self.around(i)))).1;
        blends
    }

    /// What is left of a flow along the ground of cell `i`.
    #[inline]
    fn level(&self, i: usize, [x, y, z]: [f32; 3]) -> Vec3 {
        // Sums from 0 on are never -0.
        let (p, flow) = (self.to.positions[i], Vec3::new(x + 0.0, y + 0.0, z + 0.0));
        flow - p * flow.dot(p)
    }

    /// A kind, whose limits wind.
    fn pick<T: Copy + Send + Sync>(&self, v: &[T]) -> Vec<T> {
        self.wound.par_iter().map(|&c| v[c as usize]).collect()
    }

    /// Means over the cells of `to` closest to each one of `from`.
    fn means<const S: usize>(&self, v: &[[f32; S]]) -> Vec<[f32; S]> {
        let Finer { start, own, .. } = self.finer;
        self.rows(|c| {
            let (mut sums, mut area) = ([0.0f64; S], 0.0f64);
            for &i in &own[start[c] as usize..start[c + 1] as usize] {
                let own = self.to.areas[i as usize];
                sums.iter_mut().zip(&v[i as usize]).for_each(|(sum, v)| *sum += f64::from(v * own));
                area += f64::from(own);
            }
            sums.map(|sum| (sum / area) as f32)
        })
    }

    /// Crust & plates. What only the work of plates needs stays behind, and is empty here.
    pub fn tectonics(&self, isles: Option<&Isles>, tec: &TectonicState) -> TectonicState {
        let belt_dist_km: Vec<f32> = tec.belt_dist_km.iter().map(|d| d.min(3000.0)).collect();
        let [crust_thickness_km, crust_age_myr, crust_age, boundary_stress, shear_stress, trench_depth_m, mut orogeny_lift_m, paleo_relief_m, belt_dist_km, hotspot_lift_m] = self.blend([
            &tec.crust_thickness_km,
            &tec.crust_age_myr,
            &tec.crust_age,
            &tec.boundary_stress,
            &tec.shear_stress,
            &tec.trench_depth_m,
            &tec.orogeny_lift_m,
            &tec.paleo_relief_m,
            &belt_dist_km,
            &tec.hotspot_lift_m,
        ]);
        if let Some(Isles { isles, around }) = isles {
            // Islands are as rugged as their summits are high, however small.
            orogeny_lift_m.par_iter_mut().zip(around).filter(|(_, of)| **of != archipelago::NO_ISLE).for_each(|(lift, &of)| {
                *lift = 1800.0 * smoothstep(400.0, 1500.0, isles[of as usize].summit_m);
            });
        }
        TectonicState {
            plate_id: self.pick(&tec.plate_id),
            is_continental: self.pick(&tec.is_continental),
            crust_thickness_km,
            crust_density: Vec::new(),
            crust_age_myr,
            crust_age,
            boundary_type: self.pick(&tec.boundary_type),
            boundary_stress,
            shear_stress,
            trench_depth_m,
            orogeny_lift_m,
            paleo_relief_m,
            belt_dist_km,
            boundary_cell: Vec::new(),
            subducting: self.pick(&tec.subducting),
            hotspot_lift_m,
            swell_m: Vec::new(),
            plume_volcanoes: tec.plume_volcanoes.clone(),
            shore_km: Vec::new(),
            plate_velocity: Vec::new(),
            plate_count: tec.plate_count,
        }
    }

    /// Relief of the cells of 60 km, with the gulfs, bays & ranges that fit between them. `tec` is the crust of this mesh.
    pub fn relief(&self, params: &WorldParams, tec: &TectonicState, raw: &ElevationState) -> Vec<f32> {
        let coast = Coast::new(self.from, &raw.elevation_m, params);
        let ranges = ranges::Ranges::new(params);
        let knolls = Noise3D::new(WorldSeed::from_str(&params.seed).stage_u64("fine_knolls"));
        let limit = held_freq(self.to.avg_edge_rad);
        let coves = Noise3D::new(WorldSeed::from_str(&params.seed).stage_u64("lod_micro"));
        let (gulf_freq, cove_freq) = (frequencies(GULFS), frequencies(COVES));
        let rough = params.tectonics.relief_roughness;
        let mut h = vec![0.0f32; self.to.cell_count()];
        h.par_chunks_mut(RUN).enumerate().for_each(|(run, h)| {
            let mut lies = ranges.lies();
            for (first, h) in (run * RUN..).step_by(8).zip(h.chunks_mut(8)) {
                let p = eight(|k| self.to.positions[first + k.min(h.len() - 1)]);
                let far = [3.1, 7.4, 1.9];
                let at: [[f64; 8]; 3] = from_fn(|d| p[d].map(|c| f64::from(c) + far[d]));
                // Noise of the octaves that these cells hold
                let held = |f: f32| held_share(f, limit) > 0.0;
                let gulfs = gulf_freq.map(|f| if held(f) { ranges.macro_.sample_near(&p, f) } else { [0.0; 8] });
                let coves = cove_freq.map(|f| if held(f) { coves.sample_fine_near(&at, f64::from(f)) } else { [0.0; 8] });
                let mut drops = [0.0f32; 8];
                for (k, h) in h.iter_mut().enumerate() {
                    let around = self.around(first + k);
                    let drop_m = around.iter().map(|&(c, w)| coast.drop_m(c) * w).sum::<f32>();
                    let base_m = coast.regional_altitude(self.from, self.to.positions[first + k], &around);
                    // The part of `Coast::ground_m` that these cells hold
                    let known = |freq: &[f32; 8], noise: &[[f32; 8]; 8], f: f32| noise[freq.iter().position(|&own| own == f).unwrap()][k];
                    let elev_m = base_m + octaves(GULFS, |f| held_share(f, limit), |f| known(&gulf_freq, &gulfs, f)) * gulf_m(base_m, drop_m, rough);
                    *h = elev_m + octaves(COVES, |f| held_share(f, limit), |f| known(&cove_freq, &coves, f)) * cove_m(elev_m, base_m, drop_m, rough);
                    drops[k] = drop_m;
                }
                if h.iter().all(|&h| h <= 0.0) {
                    continue;
                }
                let (uneven, lies) = (band_near(&knolls, &p, 4, 70.0, 2.0, 0.65, limit), lies(&p));
                for (k, h) in h.iter_mut().enumerate().filter(|(_, h)| **h > 0.0) {
                    let (ground_m, drop_m, i) = (*h, drops[k], first + k);
                    // On an even plain, rivers would run straight on along the rows of cells.
                    let uneven_m = (110.0 + 0.6 * drop_m.min(1000.0)) * uneven[k] * smoothstep(0.0, 120.0, ground_m);
                    *h = (ground_m + uneven_m + ranges.raised_m(self.to.positions[i], ground_m, drop_m, tec, i, limit, lies[k])).max(1.0);
                }
            }
        });
        h
    }

    /// Relief before erosion, from `relief`: its coasts are those that were `drawn`, and its waters reach the sea. `tec` is the
    /// crust of this mesh, `coarse` that of the other one.
    pub fn settled(&self, params: &WorldParams, drawn: Option<Drawn>, tec: &TectonicState, coarse: &TectonicState, mut h: Vec<f32>, sea_level_offset_m: f32) -> ElevationState {
        if let Some(Drawn { isles, of, shore_km }) = drawn {
            let seed = WorldSeed::from_str(&params.seed);
            let [held_km] = self.blend([&coarse.shore_km]);
            // Mountains born in the sea may rise out of it, see `TectonicSim`.
            let risen = |i: usize| self.around(i).iter().any(|&(c, w)| w > 0.0 && coarse.shore_km[c] == 0.0);
            let shore_km: Vec<f32> = shore_km.par_iter().enumerate().map(|(i, &km)| if km < 0.0 && risen(i) { 0.0 } else { km }).collect();
            drawing::hold_coast(self.to, &Noise3D::new(seed.stage_u64("elev_detail")), &shore_km, &held_km, &tec.hotspot_lift_m, &mut h);
            archipelago::raise_isles(self.to, seed, &isles.isles, &of, &shore_km, &tec.hotspot_lift_m, &mut h);
            smooth_floor(self.to, &mut h);
        }
        drain_puddles(self.to, &mut h);
        fill_hollows(self.to, &mut h);
        let max_land = h.par_iter().copied().reduce(|| 1.0f32, f32::max);
        ElevationState { land_norm: h.par_iter().map(|&e| (e / max_land).clamp(0.0, 1.0)).collect(), elevation_m: h, sea_level_offset_m }
    }

    /// Climates over the relief `h`, from those worked out over the relief `coarse_h` of the cells of 60 km, each with its
    /// wind. It cools down with altitude; slopes that face the wind get more rain, the others less. `even` is `evened(h)`.
    pub fn climates<const S: usize>(&self, params: &WorldParams, of: [(&ClimateState, &[Vec3]); S], coarse_h: &[f32], h: &[f32], even: &[[f32; 1]]) -> Vec<ClimateState> {
        // At most one of them knows the course of the year.
        match of.iter().position(|(climate, _)| !climate.cycle.is_empty()) {
            Some(year) => {
                let cycle = &of[year].0.cycle;
                let parts = |c: usize| [from_fn(|k| if k < 6 { cycle[c].warmth_c[k] } else { cycle[c].rain[k - 6] })];
                let whole = |[v]: [[f32; 12]; 1]| YearCycle { warmth_c: from_fn(|k| v[k] + 0.0), rain: from_fn(|k| v[6 + k] + 0.0) };
                let (cycle, mut climates) = self.climates_with(params, of, parts, whole, coarse_h, h, even);
                climates[year].cycle = cycle;
                climates
            }
            None => self.climates_with(params, of, |_| [[]; 0], |_| (), coarse_h, h, even).1,
        }
    }

    /// The same without the course of the year, and what `whole` makes of the blend of other `parts`.
    fn climates_with<T: Copy + Send, const S: usize, const K: usize, const P: usize>(
        &self,
        params: &WorldParams,
        of: [(&ClimateState, &[Vec3]); S],
        parts: impl Fn(usize) -> [[f32; K]; P] + Sync + Send,
        whole: impl Fn([[f32; K]; P]) -> T + Sync,
        coarse_h: &[f32],
        h: &[f32],
        even: &[[f32; 1]],
    ) -> (Vec<T>, Vec<ClimateState>) {
        let lapse = params.climate.lapse_rate_c_per_km / 1000.0;
        let rain = self.windward(params, of.map(|(_, wind)| wind), h, even);
        // The rain of a whole region does not change.
        let usual = self.means(&rain);
        let rows = self.rows(|c| from_fn(|s| {
            let climate = of[s].0;
            [climate.temperature_c[c] + lapse * coarse_h[c].max(0.0), climate.moisture[c], usual[c][s], climate.thermal_range_c[c]]
        }));
        let parts = self.rows(parts);
        let (first, lists): (_, [_; S]) = self.lists(|i| {
            let around = self.around(i);
            let mixed: [[f32; 4]; S] = Self::mix(&rows, around);
            (whole(Self::mix(&parts, around)), from_fn(|s| {
                let [warmth_c, moisture, usual, range_c] = mixed[s];
                [warmth_c - lapse * h[i].max(0.0), (moisture * (1.0 + rain[i][s] - usual)).clamp(0.0, 1.0), range_c]
            }))
        });
        let climate = |[temperature_c, moisture, thermal_range_c]: [Vec<f32>; 3]| ClimateState { temperature_c, moisture, thermal_range_c, cycle: Vec::new() };
        (first, lists.into_iter().map(climate).collect())
    }

    /// Land as the wind climbs it, without the bumps of single cells (m).
    pub fn evened(&self, h: &[f32]) -> Vec<[f32; 1]> {
        smoothed(self.to, h.par_iter().map(|h| [h.max(0.0)]).collect(), 2)
    }

    /// How much more humid each cell is than its region because each wind climbs there, or less where it comes down.
    fn windward<const S: usize>(&self, params: &WorldParams, winds: [&[Vec3]; S], h: &[f32], ground: &[[f32; 1]]) -> Vec<[f32; S]> {
        /// Largest change, for slopes that a steady wind climbs at more than ~0.1 m/s
        const SHARE: f32 = 0.22;
        let mesh = self.to;
        let winds = self.rows(|c| winds.map(|wind| [wind[c].x, wind[c].y, wind[c].z, 0.0]));
        let radius_m = params.planet.radius_km * 1000.0;
        let strength = SHARE * params.atmosphere.orographic_strength.min(1.5);
        let out = self.each(|i| {
            if h[i] <= 0.0 {
                return [0.0; S];
            }
            let [own_m] = ground[i];
            let nbs = mesh.neighbors_of(i);
            let slope = nbs.iter().fold(Vec3::ZERO, |sum, &nb| {
                let way = mesh.positions[nb as usize] - mesh.positions[i];
                sum + way * ((ground[nb as usize][0] - own_m) / way.length_sq())
            }) * (2.0 / nbs.len() as f32 / radius_m);
            let raised = smoothstep(30.0, 500.0, own_m);
            Self::mix(&winds, self.around(i)).map(|[x, y, z, _]| strength * (11.0 * Vec3::new(x, y, z).dot(slope)).tanh() * raised)
        });
        smoothed(mesh, out, 1)
    }

    pub fn air(&self, air: &AtmoOceanState) -> AtmoOceanState {
        let rows = self.rows(|c| {
            let wind = air.wind_vec[c];
            [[wind.x, wind.y, wind.z, air.wind_speed_ms[c], air.pressure_hpa[c], air.orographic_precip[c], air.ocean_temp_anomaly_c[c], air.coastal_fog[c]]]
        });
        let (wind_vec, [[wind_speed_ms, pressure_hpa, orographic_precip, ocean_temp_anomaly_c, coastal_fog]]) = self.lists(|i| {
            let [[x, y, z, rest @ ..]] = Self::mix(&rows, self.around(i));
            (self.level(i, [x, y, z]), [rest])
        });
        AtmoOceanState {
            wind_vec,
            wind_speed_ms,
            pressure_hpa,
            wind_zone: self.pick(&air.wind_zone),
            itcz_weight: Vec::new(),
            orographic_precip,
            advected_moisture: Vec::new(),
            wind_temp_advection_c: Vec::new(),
            ocean_temp_anomaly_c,
            coastal_fog,
        }
    }

    /// Currents & what they carry, from the sea cells around only.
    pub fn ocean(&self, ocean: &OceanState, coarse_h: &[f32], h: &[f32]) -> OceanState {
        let rows = self.rows(|c| [[ocean.current[c].x, ocean.current[c].y, ocean.current[c].z, ocean.heat_anomaly_c[c], ocean.upwelling[c]]]);
        let (current, [[heat_anomaly_c, upwelling]]) = self.lists(|i| {
            let mut around = self.around(i);
            let sum: f32 = around.iter().filter(|(c, _)| coarse_h[*c] <= 0.0).map(|a| a.1).sum();
            for (c, w) in &mut around {
                *w = if h[i] > 0.0 || coarse_h[*c] > 0.0 { 0.0 } else { *w / sum.max(1e-6) };
            }
            let [[x, y, z, rest @ ..]] = Self::mix(&rows, around);
            (self.level(i, [x, y, z]), [rest])
        });
        OceanState { current, heat_anomaly_c, upwelling }
    }
}

/// Islands of a drawn world before any drift.
pub struct Isles {
    isles: Vec<Isle>,
    /// That of each cell, or of those a little around, see `archipelago::isle_of`.
    around: Vec<u32>,
}

/// Its coasts, as precise as the sketch: no plate has changed them.
pub struct Drawn {
    isles: Arc<Isles>,
    of: Vec<u32>,
    /// Distance to the coast, see `drawing::fine_shore`.
    shore_km: Vec<f32>,
}

impl Drawn {
    /// Whether the sketch of a world, if any, still shows where its coasts are.
    pub fn wanted(params: &WorldParams) -> bool {
        params.sketch.is_some() && params.tectonics.drift_myr < 0.5 * STEP_MYR
    }

    /// Sends the islands as soon as they are known, which takes far less time.
    pub fn new(params: &WorldParams, found: Sender<Arc<Isles>>) -> Option<Self> {
        let sketch = params.sketch.as_ref()?;
        let seed = WorldSeed::from_str(&params.seed);
        let finer = fine_mesh();
        let (isles, zones) = drawing::at_once(|| drawing::isles(wide_mesh(), seed, sketch), || drawing::fine_zones(finer, seed, sketch));
        let around = archipelago::isle_of(&finer.mesh, seed, &isles, 6.0, |_| true);
        let isles = Arc::new(Isles { isles, around });
        let _ = found.send(Arc::clone(&isles));
        let (shore_km, of) = drawing::fine_shore(&finer.mesh, seed, sketch, zones, &isles.isles);
        Some(Self { isles, of, shore_km })
    }
}

/// Coordinates of eight points, side by side.
pub fn eight(p: impl Fn(usize) -> Vec3) -> [[f32; 8]; 3] {
    let p: [Vec3; 8] = from_fn(p);
    [p.map(|p| p.x), p.map(|p| p.y), p.map(|p| p.z)]
}

/// `Noise3D::fbm_band` at eight points close to each other.
pub fn band_near(noise: &Noise3D, p: &[[f32; 8]; 3], octaves: u32, mut freq: f32, lacunarity: f32, gain: f32, max_freq: f32) -> [f32; 8] {
    let norm = (1.0 - gain.powi(octaves as i32)) / (1.0 - gain);
    let (mut sum, mut amp, half_max) = ([0.0f32; 8], 1.0f32, max_freq * 0.5);
    for _ in 0..octaves {
        if freq >= max_freq {
            break;
        }
        let high = amp * if freq > half_max { (max_freq - freq) / half_max } else { 1.0 };
        sum.iter_mut().zip(noise.sample_near(p, freq)).for_each(|(sum, n)| *sum += n * high);
        freq *= lacunarity;
        amp *= gain;
    }
    sum.map(|sum| sum / norm)
}

/// Those at which `octaves` asks for the noise.
fn frequencies((_, first, finer, _): (u32, f32, f32, f32)) -> [f32; 8] {
    let mut freq = [first; 8];
    (1..8).for_each(|k| freq[k] = freq[k - 1] * finer);
    freq
}

/// As `tectonics::smooth_field`, for several fields at once.
fn smoothed<const S: usize>(mesh: &SphereMesh, fields: Vec<[f32; S]>, passes: usize) -> Vec<[f32; S]> {
    sweep(mesh, fields, passes, |_, own, [a, b, c, d, e, f], last| from_fn(|s| (own[s] * 2.0 + a[s] + b[s] + c[s] + d[s] + e[s] + f[s] * last) / (7.0 + last)))
}

/// Finest waves that a mesh holds (cycles per radian): from half of this on, they fade out of its relief, and
/// the maps add what is missing. 0 for the meshes whose relief holds none of the noise of the maps.
pub fn held_freq(cell_rad: f32) -> f32 {
    if cell_rad < BROAD_RAD { 0.63 / cell_rad } else { 0.0 }
}

/// Evens out the sea floor beside coasts that were moved, whose shelves would end in stairs of cells.
fn smooth_floor(mesh: &SphereMesh, h: &mut Vec<f32>) {
    *h = sweep(mesh, std::mem::take(h), 4, |_, &own, around, last| {
        if own > 0.0 {
            return own;
        }
        let (mut sum, mut count) = (2.0 * own, 2.0);
        for &&nb in around[..if last > 0.0 { 6 } else { 5 }].iter().filter(|&&&nb| nb <= 0.0) {
            (sum, count) = (sum + nb, count + 1.0);
        }
        (sum / count).min(-1.0)
    });
}

/// Rivers fill the hollows between hills with sediment, up to the pass water leaves by: only the deepest keep a lake.
fn fill_hollows(mesh: &SphereMesh, h: &mut [f32]) {
    const SEDIMENT_M: f32 = 60.0;
    let filled = crate::erosion::Flood::new(mesh, h).filled();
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
    let mut drops = drops_within(mesh, &ground, BROAD_RAD / mesh.avg_edge_rad);
    crate::tectonics::smooth_field(mesh, &mut drops, 3);
    drops
}

/// Largest drop from each cell of a fine mesh to those around it that are `reach` cells away, straight on from each neighbor.
fn drops_within(mesh: &SphereMesh, ground: &[f32], reach: f32) -> Vec<f32> {
    // No other cell is as near to a point this close to the center of one: nowhere do neighbors come that near.
    let sure = 0.40 * mesh.avg_edge_rad;
    // `FINE_CUTS` cells away, all those of an edge or of a triangle that was cut (see `SphereMesh::cut`) come to those of
    // another one, in the same order but for the corner that comes first. That of the first tells all others.
    const ALONG: usize = FINE_CUTS as usize - 1;
    const INSIDE: usize = ALONG * (ALONG - 1) / 2;
    // Those inside a triangle, counted from each of its corners
    const TURNED: [[usize; INSIDE]; 3] = [[0, 1, 2, 3, 4, 5, 6, 7, 8, 9], [3, 6, 8, 9, 2, 5, 7, 1, 4, 0], [9, 7, 4, 0, 8, 5, 1, 6, 2, 3]];
    let wide = (ground.len() - 2) / (FINE_CUTS * FINE_CUTS) as usize + 2;
    let edges = wide + 3 * (wide - 2) * ALONG;
    // Where the cells that were cut together begin, and their number
    let group = |i: usize| match i {
        _ if i < wide => (i, 1),
        _ if i < edges => (i - (i - wide) % ALONG, ALONG),
        _ => (i - (i - edges) % INSIDE, INSIDE),
    };
    let end = |i: usize, nb: u32| mesh.positions[i] + (mesh.positions[nb as usize] - mesh.positions[i]) * reach;
    let sure = |c: usize, p: Vec3| (mesh.positions[c] - p).length_sq() < sure * sure;
    let walk = |i: usize, nb: u32| {
        let end = end(i, nb);
        // The cell next to the last one that is the closest to the end: altogether the first one in the order of these keys
        let key = |&c: &u32| u64::from((mesh.positions[c as usize] - end).length_sq().to_bits()) << 32 | u64::from(c);
        let far = (1..reach.round() as usize).fold(nb as usize, |at, _| mesh.neighbors_of(at).iter().map(key).fold(u64::MAX, u64::min) as u32 as usize);
        if sure(far, end) { far } else { mesh.nearest_cell_from(end.normalize(), nb as usize) }
    };
    (0..ground.len())
        .into_par_iter()
        .map_init(|| (usize::MAX, [0; 6]), |(known, fars), i| {
            let (first, count) = group(i);
            if *known != first {
                *known = first;
                fars.iter_mut().zip(mesh.neighbors_of(first)).for_each(|(far, &nb)| *far = walk(first, nb));
            }
            mesh.neighbors_of(i).iter().zip(fars).map(|(&nb, far)| {
                let ((to, its), at) = (group(*far), i - first);
                let guess = to + match (its == count, *far - to) {
                    (true, 0) => at,
                    (true, turn) if count == ALONG => turn.saturating_sub(at),
                    (true, turn) => TURNED[if turn == TURNED[1][0] { 1 } else { 2 }][at],
                    _ => 0,
                };
                (ground[if sure(guess, end(i, nb)) { guess } else { walk(i, nb) }] - ground[i]).abs()
            }).fold(0.0, f32::max)
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ways_out_of_a_cell_end_where_a_walk_would() {
        let mesh = SphereMesh::generate(4).cut(FINE_CUTS);
        let around = |i: usize| mesh.neighbors_of(i).iter().map(move |&nb| (i, nb as usize));
        let closest = (0..mesh.cell_count()).flat_map(around).map(|(i, nb)| (mesh.positions[i] - mesh.positions[nb]).length()).fold(f32::MAX, f32::min);
        assert!(closest > 0.85 * mesh.avg_edge_rad, "{closest} for {}", mesh.avg_edge_rad);

        let noise = Noise3D::new(3);
        let ground: Vec<f32> = mesh.positions.iter().map(|&p| noise.fbm(p, 5, 4.0, 2.1, 0.6) * 3000.0).collect();
        for reach in [3.0, 5.97] {
            let drop = |(i, nb): (usize, usize)| {
                let p = mesh.positions[i];
                (ground[mesh.nearest_cell_from((p + (mesh.positions[nb] - p) * reach).normalize(), nb)] - ground[i]).abs()
            };
            let drops: Vec<f32> = (0..ground.len()).map(|i| around(i).map(drop).fold(0.0, f32::max)).collect();
            assert!(drops_within(&mesh, &ground, reach) == drops, "{reach} cells away");
        }
    }
}
