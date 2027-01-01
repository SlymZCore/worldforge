use rayon::prelude::*;
use crate::continents::{self, POCKET};
use crate::drawing::{self, Drawing};
use crate::pools;
use crate::sweeps::sweep;
use crate::volcanism::Plumes;
use std::collections::VecDeque;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::{
    BoundaryType, ElevationState, SphereMesh, TectonicState, WorldParams, WorldSeed,
};

const MANTLE_DENSITY: f32 = 3300.0;
/// How much lower than the interior of its continent the outer edge of a margin stands (m).
const MARGIN_DROP_M: f32 = 900.0;
/// Height below which hollows of the continents get shallow, near the coast & far inland, on the scale
/// of isostasy (m). The sea settles around 700 to 900 on that scale: inland, it stays below this.
const HOLLOWS_M: (f32, f32) = (650.0, 1000.0);
/// Gentle slope of the plains, from the heart of continents down to the coast (m).
const INLAND_RISE_M: f32 = 330.0;
/// Thickness of sediment that levels the hollows of continents (m).
const SEDIMENT_M: f32 = 120.0;
/// A cell spans tens of km: on Earth, even Tibet averages 5000 m on such an area. Above the first of these (m),
/// only this share of the height is left.
pub const HEIGHTS: (f32, f32) = (3000.0, 0.40);
/// Duration of one geological simulation step in Millions of Years (Ma).
pub const STEP_MYR: f32 = 10.0;
/// Angular drift conversion: typical Earth plate (~3.2 cm/yr) ≈ 0.005 rad/Ma.
const DRIFT_RAD_PER_MYR: f32 = 0.0046;
/// Overlap of two continents that welds them, as a share of the smaller one.
const SUTURE: f32 = 0.02;
/// Past of a drawn world: as long as the drift of a usual one.
const SETTLED_STEPS: usize = 8;
/// Height of the chains of mountains that were drawn (m).
const DRAWN_CHAIN_M: f32 = 4600.0;
/// Largest share of their relative motion that colliding continents lose in one step.
const BRAKING: f32 = 0.35;

/// Stateful, time-stepping spherical geodynamics simulator (Phase 1).
/// Plates carry their crust rigidly. Where two part, new sea floor opens halfway between them; where
/// two meet, sea floor sinks under the other plate, and continents, too light to sink, fold & weld.
/// So continents split, drift and gather whatever the plates that carry them.
#[derive(Clone, Debug)]
pub struct TectonicSim {
    plate_count: usize,
    euler_axes: Vec<Vec3>,
    euler_speeds: Vec<f32>,
    euler_poles: Vec<Vec3>,
    plate_base_age: Vec<f32>,
    /// Number of cells of continental crust: margins & arcs make up for what collisions swallow.
    continental_cells: usize,
    plumes: Plumes,
    step_index: usize,

    // Evolving per-cell crustal state carried through geological time
    plate_id: Vec<u16>,
    is_continental: Vec<bool>,
    /// Share of continental crust: `is_continental` above one half.
    continentality: Vec<f32>,
    crust_thickness_km: Vec<f32>,
    crust_age_myr: Vec<f32>,
    orogeny_lift_m: Vec<f32>,
    paleo_relief_m: Vec<f32>,
    belt_dist_km: Vec<f32>,
    hotspot_lift_m: Vec<f32>,
    swell_m: Vec<f32>,
    /// See `TectonicState::shore_km`.
    shore_km: Vec<f32>,
    /// First steps, during which plates push without moving: they give a drawn world its past, 0 without a sketch.
    settled: usize,
}

impl TectonicSim {
    /// Initializes the primordial planet at `t = 0 Ma`.
    pub fn new(mesh: &SphereMesh, seed: WorldSeed, params: &WorldParams) -> Self {
        let n = mesh.cell_count();
        let drawing = params.sketch.as_ref().map(|s| Drawing::read(mesh, seed, s, params.mesh.subdivision > 7));
        let drawn_plates = drawing.as_ref().map(|d| d.plates(mesh, seed, params.tectonics.plate_count));
        let plate_count = drawn_plates.as_ref().map_or(params.tectonics.plate_count.max(4), |&(_, count)| count);
        let mut rng = seed.stage("plates_2");

        let target_cont = ((plate_count as f32) * params.tectonics.continental_ratio)
            .round()
            .clamp(1.0, (plate_count - 1).max(1) as f32) as usize;

        let sc_pole = rng.unit_sphere();
        let sc_bias = params.tectonics.supercontinent_cycle.clamp(0.0, 1.0);

        let mut centers = Vec::with_capacity(plate_count);
        let mut euler_axes = Vec::with_capacity(plate_count);
        let mut euler_speeds = Vec::with_capacity(plate_count);
        let mut euler_poles = Vec::with_capacity(plate_count);
        let mut plate_weights = Vec::with_capacity(plate_count);
        let mut plate_base_age = Vec::with_capacity(plate_count);

        // The tides of the sun act in the plane of the orbit, tilted from the equator: braking the
        // rotation, they may drag plates westwards around an axis that leans with the planet
        // (Doglioni's "westward drift"; a debated mechanism), harder when the planet spins fast.
        let (lean, turn) = (params.planet.axial_tilt_deg.to_radians(), seed.stage("tectonics_tides").range_f32(0.0, 6.283));
        let drift_axis = Vec3::new(lean.sin() * turn.cos(), lean.cos(), lean.sin() * turn.sin());
        let drift = 0.32 * (24.0 / params.planet.rotation_hours.max(1.0)).clamp(0.15, 3.0).sqrt();
        let mut grip_rng = seed.stage("tectonics_grip");

        for i in 0..plate_count {
            let is_cont = i < target_cont;
            let raw_center = rng.unit_sphere();
            let center = if is_cont && sc_bias > 0.01 {
                (raw_center * (1.0 - sc_bias * 0.72) + sc_pole * (sc_bias * 0.72)).normalize()
            } else if !is_cont && sc_bias > 0.25 {
                let repel = (sc_bias - 0.25) * 0.65;
                (raw_center * (1.0 - repel) - sc_pole * repel).normalize()
            } else {
                raw_center
            };

            let axis = rng.unit_sphere();
            let speed = rng.range_f32(0.38, 1.15);
            centers.push(center);
            // Plates slide more or less easily on the mantle: continents have deep roots.
            let grip = grip_rng.range_f32(0.3, 1.3) * if is_cont { 0.6 } else { 1.0 };
            let pole = axis * speed + drift_axis * (drift * grip);
            let speed = pole.length();
            let axis = pole.normalize();
            euler_axes.push(axis);
            euler_speeds.push(speed);
            euler_poles.push(pole);
            plate_weights.push(if i < plate_count / 2 {
                rng.range_f32(0.95, 1.28)
            } else {
                rng.range_f32(0.62, 0.95)
            });
            plate_base_age.push(rng.range_f32(35.0, 120.0));
        }

        let warp_noise = Noise3D::new(seed.stage_u64("tectonics_warp"));
        let craton_noise = Noise3D::new(seed.stage_u64("tectonics_craton"));
        let paleo_noise = Noise3D::new(seed.stage_u64("tectonics_paleo"));

        let plate_id = match drawn_plates {
            Some((plate_id, _)) => plate_id,
            None => assign_plates(mesh, &centers, &plate_weights, &warp_noise),
        };
        let is_continental = match &drawing {
            Some(d) => {
                d.push_plates(mesh, &plate_id, &mut euler_poles);
                for (k, pole) in euler_poles.iter().enumerate() {
                    (euler_axes[k], euler_speeds[k]) = (pole.normalize(), pole.length());
                }
                d.crust.clone()
            }
            None => {
                let share = continents::crust_share(params.planet.land_fraction);
                continents::lay_out(mesh, seed, &centers[..target_cont], share)
            }
        };

        // Primordial crust with varied cratonic basins, shields & ancient eroded highlands
        let crust = |i: usize| {
            let pid = plate_id[i] as usize;
            let p = mesh.positions[i];
            let is_c = is_continental[i];

            // Smooth structural fold phase for primordial ancient ranges
            let fold_seed_km = (craton_noise.fbm(p + Vec3::new(3.1, 6.4, 1.9), 2, 1.8, 2.0, 0.5) * 0.5 + 0.5) * 420.0;
            if is_c {
                // Realistic continental cratons: lowlands/basins + ancient eroded mountain belts (1200–2200 m)
                let craton = craton_noise.fbm(p, 4, 2.8, 2.05, 0.52);
                let old_belt = paleo_noise.ridged(p, 4, 3.6, 2.1, 0.52);
                let thickness_km = (33.0 + craton * 2.4 + (old_belt - 0.45) * 2.2).clamp(29.0, 38.0);
                let age = (1600.0 + craton * 1800.0).clamp(300.0, 3200.0);
                // Ancient Appalachian/Ural-style eroded ranges along narrow cratonic sutures, low plains elsewhere
                let ancient_chain = smoothstep(0.54, 0.88, old_belt) * 1950.0;
                let rolling_hills = craton * 280.0;
                ((thickness_km, age), ((ancient_chain + rolling_hills).clamp(-220.0, 2200.0), fold_seed_km))
            } else {
                let abyss = craton_noise.fbm(p, 3, 3.0, 2.0, 0.5);
                let age = (plate_base_age[pid] + abyss * 35.0).clamp(15.0, 160.0);
                ((6.4 + 2.0 * (age / 200.0).sqrt(), age), (abyss * 140.0, fold_seed_km))
            }
        };
        let ((crust_thickness_km, crust_age_myr), (paleo_relief_m, belt_dist_km)): ((Vec<f32>, Vec<f32>), (Vec<f32>, Vec<f32>)) = (0..n).into_par_iter().map(crust).unzip();

        let settled = if drawing.is_some() { SETTLED_STEPS } else { 0 };
        let mut sim = Self {
            plate_count,
            euler_axes,
            euler_speeds,
            euler_poles,
            plate_base_age,
            continental_cells: is_continental.iter().filter(|&&c| c).count(),
            plumes: Plumes::new(seed, params.tectonics.hotspot_count, params.planet.radius_km),
            step_index: 0,
            plate_id,
            continentality: is_continental.iter().map(|&c| c as u8 as f32).collect(),
            is_continental,
            crust_thickness_km,
            crust_age_myr,
            orogeny_lift_m: vec![0.0; n],
            paleo_relief_m,
            belt_dist_km,
            hotspot_lift_m: vec![0.0; n],
            swell_m: vec![0.0; n],
            shore_km: drawing.as_ref().map_or(Vec::new(), |d| d.shore_km.clone()),
            settled,
        };
        for _ in 0..settled {
            sim.advance_step(mesh, seed, params);
        }
        if let Some(d) = &drawing {
            // Around the chains & arcs that were drawn, they replace what the plates have raised & older mountains.
            for i in 0..n {
                // New land only rises from the ocean floor.
                if d.crust[i] || d.axis_km[i] < 800.0 {
                    sim.shore_km[i] = d.shore_km[i];
                }
                let free = smoothstep(400.0, 800.0, d.axis_km[i]);
                sim.orogeny_lift_m[i] = sim.orogeny_lift_m[i] * free + DRAWN_CHAIN_M * d.chain[i];
                let thick = sim.crust_thickness_km[i];
                sim.crust_thickness_km[i] = lerp(thick.min(34.0), thick, free) + 11.0 * d.chain[i];
                if d.chain[i] > 0.0 {
                    sim.paleo_relief_m[i] *= 1.0 - d.chain[i].min(1.0);
                    sim.crust_age_myr[i] = lerp(sim.crust_age_myr[i], 260.0, smoothstep(0.0, 0.5, d.chain[i]));
                    sim.belt_dist_km[i] = d.axis_km[i] * params.planet.radius_km / 6371.0;
                }
            }
        }
        sim
    }

    pub fn step_index(&self) -> usize {
        self.step_index - self.settled
    }

    /// Advances the planetary geodynamics by `STEP_MYR` (10 Ma):
    /// 1. Carries the crust along with the plates (see [`Self::carry_crust`])
    /// 2. Slows down the continents that collide
    /// 3. Accumulates folded multi-ridge orogeny, subduction arcs, rifts & oceanic spreading
    /// 4. Builds volcanoes above the mantle plumes & carries the older ones along (see [`crate::volcanism`])
    pub fn advance_step(&mut self, mesh: &SphereMesh, seed: WorldSeed, params: &WorldParams) {
        let n = mesh.cell_count();
        let dt = STEP_MYR;
        self.step_index += 1;

        let fold_noise = Noise3D::new(seed.stage_u64("tectonics_fold"));

        let motion: Vec<(Vec3, f32)> = self.euler_axes.iter().zip(&self.euler_speeds).map(|(&a, &s)| (a, s * DRIFT_RAD_PER_MYR)).collect();
        if self.step_index > self.settled {
            self.carry_crust(mesh, dt);
        }

        // 4. Compute active boundaries at this step and inject incremental folding / thickening / rifting
        let (btype, raw_stress, raw_shear, is_subducting, boundary_cells) =
            classify_boundaries(mesh, &self.plate_id, &self.is_continental, &self.euler_poles, &self.plate_base_age);

        let belt_hops: u16 = match mesh.subdivision {
            0..=4 => 3,
            5 => 5,
            6 => 8,
            _ => 12,
        };
        let hop_km = mesh.avg_edge_rad * params.planet.radius_km;

        // Number of cells to the closest boundary of the same plate, and the cell of it that is the closest
        let mut dist = vec![u16::MAX; n];
        let mut source = vec![0u32; n];
        let mut queue = VecDeque::with_capacity(boundary_cells.len() * 2);
        for &i in &boundary_cells {
            (dist[i], source[i]) = (0, i as u32);
            queue.push_back(i);
        }
        while let Some(u) = queue.pop_front() {
            if dist[u] >= belt_hops {
                break;
            }
            for &nb in mesh.neighbors_of(u) {
                let v = nb as usize;
                if dist[v] == u16::MAX && self.plate_id[v] == self.plate_id[u] {
                    (dist[v], source[v]) = (dist[u] + 1, source[u]);
                    queue.push_back(v);
                }
            }
        }

        let (step_index, settled) = (self.step_index, self.settled);
        let cells = (&mut self.belt_dist_km, &mut self.orogeny_lift_m, &mut self.crust_thickness_km, &mut self.crust_age_myr, &mut self.paleo_relief_m, &mut self.is_continental, &mut self.continentality);
        let reached = cells.into_par_iter().enumerate().filter(|&(u, _)| dist[u] != u16::MAX);
        reached.for_each(|(u, (belt_dist_km, orogeny_lift_m, crust_thickness_km, crust_age_myr, paleo_relief_m, is_continental, continentality))| {
            let (d, i) = (dist[u], source[u] as usize);
            // Normalize convergence magnitude so real active boundaries always build genuine mountain belts
            let mag = (raw_stress[i].abs() * 1.85).clamp(0.25, 1.65);
            let sh = raw_shear[i];
            let bt = btype[i];
            let sub = is_subducting[i];
            let df = d as f32;
            let max_f = belt_hops as f32;
            let norm_d = (df / max_f).clamp(0.0, 1.0);

            // Multi-ridge folding wave modulated along-strike so collisions build natural folded ranges!
            let p = mesh.positions[u];
            let fold = fold_noise.ridged(p + Vec3::new(step_index as f32 * 0.03, 1.7, 3.1), 4, 8.5, 2.05, 0.54);
            let along_var = (fold_noise.fbm(p + Vec3::new(5.2, 8.1, 2.4), 3, 3.8, 2.0, 0.5) * 0.5 + 0.5).clamp(0.35, 1.0);
            let fold_mod = (0.52 + 0.95 * fold) * (0.45 + 0.55 * along_var);

            // Imprint geodesic distance from active thrust front so LoD builds parallel folded mountain arcs!
            if matches!(
                bt,
                BoundaryType::Collision
                    | BoundaryType::SubductionContinental
                    | BoundaryType::SubductionOceanic
                    | BoundaryType::ContinentalRift
            ) {
                *belt_dist_km = df * hop_km;
            }

            match bt {
                // Continents that collide soon weld, see `weld_continents`: in place, nothing else would stop them.
                BoundaryType::Collision if (2..=settled).contains(&step_index) => {}
                BoundaryType::Collision => {
                    // Active Himalayan/Alpine collision: builds soaring folded ranges (4500–8000 m peaks)
                    let front = (-((df - 1.3) / (max_f * 0.36)).powi(2)).exp();
                    let plateau = (1.0 - norm_d).powf(1.60);
                    let max_orog = 6800.0;
                    let headroom = (1.0 - *orogeny_lift_m / max_orog).clamp(0.0, 1.0);
                    let dlift = mag * (2150.0 * front + 760.0 * plateau) * fold_mod * headroom;
                    *orogeny_lift_m = (*orogeny_lift_m + dlift).min(max_orog);

                    let max_thick = 52.0;
                    let t_head = (1.0 - (*crust_thickness_km - 33.0) / (max_thick - 33.0)).clamp(0.0, 1.0);
                    *crust_thickness_km = (*crust_thickness_km + mag * 3.0 * plateau * t_head).min(max_thick);
                    *crust_age_myr = *crust_age_myr * (0.86 + 0.14 * norm_d);
                }
                BoundaryType::SubductionContinental => {
                    if !sub && *is_continental {
                        // Active Andean volcanic cordillera (3200–6200 m peaks)
                        let peak_d = (max_f * 0.25).max(1.0);
                        let width = (max_f * 0.28).max(1.0);
                        let arc = (-((df - peak_d) / width).powi(2)).exp();
                        let back = (1.0 - norm_d).powf(1.85) * 0.35;
                        let max_orog = 5600.0;
                        let headroom = (1.0 - *orogeny_lift_m / max_orog).clamp(0.0, 1.0);
                        let dlift = mag * (1950.0 * arc + 540.0 * back) * fold_mod * headroom;
                        *orogeny_lift_m = (*orogeny_lift_m + dlift).min(max_orog);

                        let max_thick = 48.0;
                        let t_head = (1.0 - (*crust_thickness_km - 33.0) / (max_thick - 33.0)).clamp(0.0, 1.0);
                        *crust_thickness_km = (*crust_thickness_km + mag * 2.4 * (arc + back * 0.4) * t_head).min(max_thick);
                    }
                }
                BoundaryType::SubductionOceanic => {
                    if !sub {
                        // Volcanic island arc (1800–3800 m peaks rising from seafloor)
                        let peak_d = (max_f * 0.24).max(1.0);
                        // Their islands are 30 to 100 km wide, and 36,000 km2 at most on Earth (New Britain).
                        let width = (max_f * 0.09).max(0.6);
                        let arc = (-((df - peak_d) / width).powi(2)).exp();
                        // Arcs are strings of islands: many of their volcanoes never reach the surface.
                        let island = fold_noise.fbm(p + Vec3::new(9.3, 2.6, 7.1), 3, 24.0, 2.0, 0.6);
                        let max_orog = 1900.0 + 2900.0 * smoothstep(-0.10, 0.35, island);
                        let headroom = (1.0 - *orogeny_lift_m / max_orog).clamp(0.0, 1.0);
                        let dlift = mag * 1850.0 * arc * fold_mod * headroom;
                        *orogeny_lift_m = (*orogeny_lift_m + dlift).min(max_orog);
                        *crust_thickness_km = (*crust_thickness_km + mag * 2.2 * arc).min(24.0);
                    }
                }
                BoundaryType::MidOceanRidge => {
                    if d <= 1 && !*is_continental {
                        *crust_age_myr = 0.0;
                        *crust_thickness_km = 6.4;
                    }
                }
                BoundaryType::ContinentalRift => {
                    if *is_continental {
                        let graben = (-(df / (max_f * 0.20).max(0.8)).powi(2)).exp();
                        let shoulder_d = (max_f * 0.36).max(1.3);
                        let shoulder = (-((df - shoulder_d) / (max_f * 0.24).max(1.0)).powi(2)).exp();
                        *crust_thickness_km = (*crust_thickness_km - mag * 1.6 * graben).max(13.0);
                        *paleo_relief_m = (*paleo_relief_m + mag * 140.0 * shoulder).min(1200.0);
                        if d == 0 && *crust_thickness_km < 16.0 {
                            *is_continental = false;
                            *continentality = 0.0;
                            *crust_thickness_km = 6.5;
                            *crust_age_myr = 0.0;
                            *orogeny_lift_m = 0.0;
                            *paleo_relief_m = 0.0;
                        }
                    }
                }
                BoundaryType::Transform => {
                    if d <= 1 {
                        *paleo_relief_m = (*paleo_relief_m + sh * 65.0 * (fold - 0.45)).clamp(-400.0, 1100.0);
                    }
                }
                BoundaryType::None => {}
            }
        });

        // 5. Mantle plumes: they stay in place & pierce the plates that slide over them.
        let now = self.step_index as f32 * dt;
        self.plumes.advance(mesh, &self.plate_id, &self.is_continental, &self.crust_age_myr, &motion, now, dt);
        (self.hotspot_lift_m, self.swell_m) = self.plumes.relief(mesh, &self.plate_id, now);

        // Mountains born in the sea since the world was drawn may rise out of it, like those of any world.
        for (shore, &lift) in self.shore_km.iter_mut().zip(&self.orogeny_lift_m) {
            if *shore < 0.0 && lift > 700.0 {
                *shore = 0.0;
            }
        }

        // Carrying the crust already spreads mountains into foothills.
        smooth_field(mesh, &mut self.belt_dist_km, 2);

        let _ = params;
    }

    /// Moves every plate for `dt` Ma with all it bears: each cell receives the crust that comes from
    /// upstream on some plate.
    /// - Several plates claim it: continents stay on top, and the older sea floor sinks.
    /// - None does: the plates have parted, and new sea floor rises there.
    fn carry_crust(&mut self, mesh: &SphereMesh, dt: f32) {
        let n = mesh.cell_count();
        // Realistic geological erosion timescales: ~150 Ma for active orogens, ~320 Ma for old paleo-ranges
        let orog_decay = 1.0 - (-dt / 150.0).exp();
        let paleo_keep = (-dt / 320.0).exp();
        let thick_relax = 1.0 - (-dt / 220.0).exp();

        let mut lands = vec![0usize; self.plate_count];
        let mut present = vec![false; self.plate_count];
        for i in 0..n {
            present[self.plate_id[i] as usize] = true;
            lands[self.plate_id[i] as usize] += self.is_continental[i] as usize;
        }
        let present: Vec<usize> = (0..self.plate_count).filter(|&p| present[p]).collect();

        /// Crust a plate brings to a cell.
        #[derive(Clone, Copy)]
        struct Arrival {
            plate: usize,
            /// Part of the cell this plate fills.
            share: f32,
            continentality: f32,
            nearest: usize,
            from: [(usize, f32); 3],
        }
        #[derive(Clone, Copy)]
        struct Crust {
            plate: u16,
            continentality: f32,
            thick: f32,
            age: f32,
            orog: f32,
            paleo: f32,
            belt: f32,
            shore: f32,
            /// Other plate whose continent collides here.
            hit: u16,
        }
        const NOBODY: u16 = u16::MAX;
        /// Of the sea floor that opens: far from any drawn coast.
        const OFFSHORE_KM: f32 = -2000.0;

        // The fastest plate goes that many cells further, whatever the way.
        let fastest = present.iter().map(|&p| self.euler_speeds[p].abs()).fold(0.0, f32::max);
        let around = plates_around(mesh, &self.plate_id, fastest * dt * DRIFT_RAD_PER_MYR);

        let far = |cell: usize, dir: Vec3| (mesh.positions[cell] - dir).length_sq();
        let carried: Vec<Crust> = (0..n)
            .into_par_iter()
            // Each cell is often next to the one before, & what each plate brings there too.
            .map_init(|| [0usize; 32], |last, i| {
                let mut best: Option<Arrival> = None;
                let (mut filled, mut hit) = (0.0f32, NOBODY);
                for p in (0..self.plate_count).filter(|&p| around[i] >> p & 1 != 0) {
                    let angle = -self.euler_speeds[p] * dt * DRIFT_RAD_PER_MYR;
                    let upstream = mesh.positions[i].rotate_around(self.euler_axes[p], angle).normalize();
                    let hint = if far(last[p], upstream) < far(i, upstream) { last[p] } else { i };
                    let (nearest, from) = mesh.sample_weights_from(upstream, hint);
                    last[p] = nearest;
                    let (mut share, mut land) = (0.0f32, 0.0f32);
                    for (c, w) in from {
                        if self.plate_id[c] as usize == p {
                            share += w;
                            land += w * self.continentality[c];
                        }
                    }
                    if share <= 0.0 {
                        continue;
                    }
                    filled += share;
                    let new = Arrival { plate: p, share, continentality: land / share, nearest, from };
                    let Some(old) = best else {
                        best = Some(new);
                        continue;
                    };
                    let solid = |a: &Arrival| a.share >= 0.5;
                    let is_land = |a: &Arrival| a.continentality > 0.5;
                    let wins = if solid(&new) != solid(&old) {
                        solid(&new)
                    } else if !solid(&new) {
                        new.share > old.share
                    } else if is_land(&new) != is_land(&old) {
                        is_land(&new)
                    } else if is_land(&new) {
                        lands[p] > lands[old.plate]
                    } else {
                        self.plate_base_age[p] < self.plate_base_age[old.plate]
                    };
                    if solid(&new) && solid(&old) && is_land(&new) && is_land(&old) {
                        hit = if wins { old.plate } else { p } as u16;
                    }
                    if wins {
                        best = Some(new);
                    }
                }
                let Some(a) = best.filter(|_| filled >= 0.5) else {
                    return Crust { plate: NOBODY, continentality: 0.0, thick: 6.4, age: 0.0, orog: 0.0, paleo: 0.0, belt: 0.0, shore: OFFSHORE_KM, hit };
                };

                // Crust of the same kind around the place it comes from.
                let is_c = a.continentality > 0.5;
                let (mut sum, mut thick, mut age, mut orog, mut paleo, mut belt) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
                for (c, w) in a.from {
                    if self.plate_id[c] as usize == a.plate && self.is_continental[c] == is_c {
                        // Mostly the closest cell: a plain blend would wear mountains down at each step.
                        let w = w * w * w;
                        sum += w;
                        thick += w * self.crust_thickness_km[c];
                        age += w * self.crust_age_myr[c];
                        orog += w * self.orogeny_lift_m[c];
                        paleo += w * self.paleo_relief_m[c];
                        belt += w * self.belt_dist_km[c];
                    }
                }
                if sum > 0.0 {
                    let inv = 1.0 / sum;
                    (thick, age, orog, paleo, belt) = (thick * inv, age * inv, orog * inv, paleo * inv, belt * inv);
                } else {
                    let c = a.nearest;
                    (thick, age) = if is_c { (30.0, 500.0) } else { (7.2, 100.0) };
                    (orog, paleo, belt) = (self.orogeny_lift_m[c], self.paleo_relief_m[c], self.belt_dist_km[c]);
                }
                let shore = if self.shore_km.is_empty() { 0.0 } else { self.shore_km[a.nearest] };
                // Active mountain chains slowly erode into ancient Appalachian/Ural-scale ranges (1500–2600 m)
                let eroded = orog * orog_decay;
                Crust {
                    plate: a.plate as u16,
                    continentality: a.continentality,
                    thick: thick + (if is_c { 33.2 } else { 7.2 } - thick) * thick_relax,
                    age: (age + dt).min(if is_c { 3500.0 } else { 230.0 }),
                    orog: orog - eroded,
                    paleo: (paleo * paleo_keep + eroded * 0.52).clamp(-300.0, 2600.0),
                    belt,
                    shore,
                    hit,
                }
            })
            .collect();

        let mut overlap = vec![0usize; self.plate_count * self.plate_count];
        for (i, c) in carried.iter().enumerate() {
            if c.hit != NOBODY && c.plate != NOBODY {
                overlap[c.plate as usize * self.plate_count + c.hit as usize] += 1;
            }
            self.plate_id[i] = c.plate;
            self.continentality[i] = c.continentality;
            self.crust_thickness_km[i] = c.thick;
            self.crust_age_myr[i] = c.age;
            self.orogeny_lift_m[i] = c.orog;
            self.paleo_relief_m[i] = c.paleo;
            self.belt_dist_km[i] = c.belt;
        }
        for (shore, c) in self.shore_km.iter_mut().zip(&carried) {
            *shore = c.shore;
        }

        // Both plates that part receive the sea floor on their side of the new ridge.
        self.spread_plates(mesh);
        for i in continents::small_patches(mesh, |i| self.plate_id[i], 0.0006) {
            self.plate_id[i] = NOBODY;
        }
        self.spread_plates(mesh);

        self.keep_continental_area(mesh);
        self.weld_continents(&overlap, &lands);
    }

    /// Gives cells without a plate to the closest one.
    fn spread_plates(&mut self, mesh: &SphereMesh) {
        let bare = |id: u16| id == u16::MAX;
        let edge: Vec<usize> = (0..self.plate_id.len())
            .into_par_iter()
            .filter(|&i| !bare(self.plate_id[i]) && mesh.neighbors_of(i).iter().any(|&v| bare(self.plate_id[v as usize])))
            .collect();
        let mut queue = VecDeque::from(edge);
        while let Some(i) = queue.pop_front() {
            for &nb in mesh.neighbors_of(i) {
                if bare(self.plate_id[nb as usize]) {
                    self.plate_id[nb as usize] = self.plate_id[i];
                    queue.push_back(nb as usize);
                }
            }
        }
    }

    /// Continents have kept about the same area for 3 billion years: sediment & arcs added along
    /// their margins balance what collisions & subduction destroy. Also closes the scraps of sea
    /// floor trapped inside them.
    fn keep_continental_area(&mut self, mesh: &SphereMesh) {
        let mut sorted = self.continentality.clone();
        let rank = sorted.len() - self.continental_cells.clamp(1, sorted.len());
        let (_, edge, _) = sorted.select_nth_unstable_by(rank, |a, b| a.total_cmp(b));
        let shift = 0.5 - edge.clamp(0.10, 0.70);
        for c in &mut self.continentality {
            if *c > 0.02 {
                *c = (*c + shift).clamp(0.0, 1.0);
            }
        }
        let mut land: Vec<bool> = self.continentality.iter().map(|&c| c > 0.5).collect();
        for i in continents::small_patches(mesh, |i| land[i] as u16, POCKET) {
            // Small islands of continental crust, such as Madagascar, may live on.
            if !land[i] {
                land[i] = true;
                self.continentality[i] = 1.0;
                // Kilometers of sediment make up for the crust that is missing.
                self.crust_thickness_km[i] = self.crust_thickness_km[i].max(33.0);
            }
        }
        for i in 0..land.len() {
            // New continental crust starts as a thin & low margin.
            if land[i] && self.crust_thickness_km[i] < 24.0 {
                self.crust_thickness_km[i] = 28.0;
                self.crust_age_myr[i] = self.crust_age_myr[i].max(300.0);
            } else if !land[i] && self.crust_thickness_km[i] > 24.0 {
                self.crust_thickness_km[i] = 8.0;
                self.crust_age_myr[i] = self.crust_age_myr[i].min(120.0);
            }
        }
        self.is_continental = land;
    }

    /// Continents that collide resist, slow each other down and end up drifting as one.
    fn weld_continents(&mut self, overlap: &[usize], lands: &[usize]) {
        for p in 0..self.plate_count {
            for q in p + 1..self.plate_count {
                let cells = overlap[p * self.plate_count + q] + overlap[q * self.plate_count + p];
                let smaller = lands[p].min(lands[q]) as f32;
                if cells == 0 || smaller == 0.0 {
                    continue;
                }
                let brake = (cells as f32 / (SUTURE * smaller)).min(1.0) * BRAKING;
                let (a, b) = (lands[p] as f32, lands[q] as f32);
                let common = (self.euler_poles[p] * a + self.euler_poles[q] * b) * (1.0 / (a + b));
                for k in [p, q] {
                    self.euler_poles[k] = self.euler_poles[k] + (common - self.euler_poles[k]) * brake;
                }
            }
        }
        for k in 0..self.plate_count {
            self.euler_speeds[k] = self.euler_poles[k].length();
            if self.euler_speeds[k] > 1e-4 {
                self.euler_axes[k] = self.euler_poles[k].normalize();
            }
        }
    }

    /// Builds an immutable `TectonicState` snapshot at the current geological time.
    pub fn snapshot(&self, mesh: &SphereMesh, params: &WorldParams) -> TectonicState {
        let n = mesh.cell_count();
        let plate_velocity: Vec<Vec3> = (0..n)
            .into_par_iter()
            .map(|i| self.euler_poles[self.plate_id[i] as usize].cross(mesh.positions[i]))
            .collect();

        let (btype, raw_stress, raw_shear, is_subducting, boundary_cells) = classify_boundaries(
            mesh,
            &self.plate_id,
            &self.is_continental,
            &self.euler_poles,
            &self.plate_base_age,
        );

        let max_hops: u16 = match mesh.subdivision {
            0..=4 => 4,
            5 => 6,
            6 => 10,
            _ => 15,
        };

        let mut boundary_dist = vec![u16::MAX; n];
        let mut queue = VecDeque::with_capacity(boundary_cells.len() * 2);
        let mut stress = raw_stress;
        let mut shear = raw_shear;
        let mut prop_type = btype;
        let mut prop_sub = is_subducting;
        let mut trench_depth_m = vec![0.0f32; n];
        let mut instant_orog = self.orogeny_lift_m.clone();
        let mut snap_belt_dist = self.belt_dist_km.clone();
        let hop_km = mesh.avg_edge_rad * params.planet.radius_km;

        let mut boundary_cell = vec![u32::MAX; n];
        for &i in &boundary_cells {
            boundary_dist[i] = 0;
            boundary_cell[i] = i as u32;
            queue.push_back(i);
        }

        while let Some(u) = queue.pop_front() {
            let d = boundary_dist[u];
            let df = d as f32;
            let max_f = max_hops as f32;
            let norm_d = (df / max_f).clamp(0.0, 1.0);
            let mag = stress[u].abs().clamp(0.0, 1.5);

            match prop_type[u] {
                BoundaryType::SubductionContinental => {
                    if prop_sub[u] && !self.is_continental[u] {
                        let prof = (-(df / (max_f * 0.22).max(1.0)).powi(2)).exp();
                        trench_depth_m[u] = trench_depth_m[u].min(-mag * 4200.0 * prof);
                    } else if self.is_continental[u] && self.step_index == 0 {
                        // Even at t=0, show nascent Andean front
                        let arc = (-((df - max_f * 0.24) / (max_f * 0.30).max(1.0)).powi(2)).exp();
                        instant_orog[u] = instant_orog[u].max(mag * 1800.0 * arc);
                    }
                }
                BoundaryType::SubductionOceanic => {
                    if prop_sub[u] {
                        let prof = (-(df / (max_f * 0.20).max(1.0)).powi(2)).exp();
                        trench_depth_m[u] = trench_depth_m[u].min(-mag * 4600.0 * prof);
                    } else if self.step_index == 0 {
                        let arc = (-((df - max_f * 0.22) / (max_f * 0.10).max(0.8)).powi(2)).exp();
                        instant_orog[u] = instant_orog[u].max(mag * 1800.0 * arc);
                    }
                }
                BoundaryType::Collision if self.step_index == 0 => {
                    let front = (1.0 - norm_d).powf(1.4);
                    instant_orog[u] = instant_orog[u].max(mag * 3200.0 * front);
                    snap_belt_dist[u] = df * hop_km;
                }
                BoundaryType::MidOceanRidge => {
                    let swell = (1.0 - norm_d).powf(1.4);
                    instant_orog[u] = instant_orog[u].max(mag * 1550.0 * swell);
                    if d == 0 {
                        trench_depth_m[u] = trench_depth_m[u].min(-420.0 * mag);
                    }
                }
                BoundaryType::ContinentalRift => {
                    let graben = (-(df / (max_f * 0.18).max(0.8)).powi(2)).exp();
                    trench_depth_m[u] = trench_depth_m[u].min(-mag * 1450.0 * graben);
                }
                BoundaryType::Transform if d == 0 => {
                    trench_depth_m[u] = trench_depth_m[u].min(-320.0 * shear[u]);
                }
                _ => {}
            }

            if d >= max_hops {
                continue;
            }
            let s_u = stress[u];
            let sh_u = shear[u];
            let bt_u = prop_type[u];
            let sub_u = prop_sub[u];
            let pid_u = self.plate_id[u];

            for &nb in mesh.neighbors_of(u) {
                let v = nb as usize;
                if boundary_dist[v] == u16::MAX && self.plate_id[v] == pid_u {
                    let next_d = d + 1;
                    boundary_dist[v] = next_d;
                    boundary_cell[v] = boundary_cell[u];
                    let decay = 1.0 - next_d as f32 / (max_hops as f32 + 1.0);
                    stress[v] = s_u * decay * decay;
                    shear[v] = sh_u * decay * decay;
                    prop_type[v] = bt_u;
                    prop_sub[v] = sub_u;
                    queue.push_back(v);
                }
            }
        }

        smooth_field(mesh, &mut stress, 2);
        smooth_field(mesh, &mut trench_depth_m, 1);
        smooth_field(mesh, &mut snap_belt_dist, 2);

        let age_cap = (120.0 + (self.step_index as f32 * STEP_MYR) * 0.45).clamp(110.0, 230.0);
        let crust_density: Vec<f32> = (0..n)
            .into_par_iter()
            .map(|i| {
                if self.is_continental[i] {
                    2740.0
                } else {
                    let a = (self.crust_age_myr[i] / 200.0).clamp(0.0, 1.0);
                    2910.0 + 175.0 * a.sqrt()
                }
            })
            .collect();

        let crust_age: Vec<f32> = (0..n)
            .into_par_iter()
            .map(|i| {
                if self.is_continental[i] {
                    (self.crust_age_myr[i] / 2800.0).clamp(0.0, 1.0)
                } else {
                    (self.crust_age_myr[i] / age_cap).clamp(0.0, 1.0)
                }
            })
            .collect();

        let _ = params;
        TectonicState {
            plate_id: self.plate_id.clone(),
            is_continental: self.is_continental.clone(),
            crust_thickness_km: self.crust_thickness_km.clone(),
            crust_density,
            crust_age_myr: self.crust_age_myr.clone(),
            crust_age,
            boundary_type: prop_type,
            boundary_stress: stress,
            shear_stress: shear,
            trench_depth_m,
            orogeny_lift_m: instant_orog,
            paleo_relief_m: self.paleo_relief_m.clone(),
            belt_dist_km: snap_belt_dist,
            boundary_cell,
            subducting: prop_sub,
            hotspot_lift_m: self.hotspot_lift_m.clone(),
            swell_m: self.swell_m.clone(),
            plume_volcanoes: self.plumes.volcanoes.clone(),
            shore_km: self.shore_km.clone(),
            plate_velocity,
            plate_count: self.plate_count,
        }
    }
}

/// Convenience one-shot runner for tests or non-cached calls.
pub fn run_tectonics_phase1(
    mesh: &SphereMesh,
    seed: WorldSeed,
    params: &WorldParams,
) -> TectonicState {
    let mut sim = TectonicSim::new(mesh, seed, params);
    let steps = (params.tectonics.drift_myr / STEP_MYR).round().clamp(0.0, 25.0) as usize;
    for _ in 0..steps {
        sim.advance_step(mesh, seed, params);
    }
    sim.snapshot(mesh, params)
}

/// Stage 2 (Phase 1 — Airy Isostasy & Time-Accumulated Relief):
/// Combines Airy crustal buoyancy, active folded orogens, eroded paleo-highlands,
/// trenches, volcanic island chains, and multi-scale 3D relief.
pub fn run_elevation_phase1(
    mesh: &SphereMesh,
    seed: WorldSeed,
    params: &WorldParams,
    tec: &TectonicState,
) -> ElevationState {
    let n = mesh.cell_count();
    let cont_noise = Noise3D::new(seed.stage_u64("elev_continent"));
    let ridge_noise = Noise3D::new(seed.stage_u64("elev_ridge"));
    let detail_noise = Noise3D::new(seed.stage_u64("elev_detail"));

    let orogeny = params.tectonics.orogeny_strength;
    let rough = params.tectonics.relief_roughness;

    // 1. Airy Isostatic Equilibrium baseline from crustal thickness & density
    // Uses a realistic mantle-crust compensation scale so standard 33 km continental crust
    // sits gently around +350..+850 m (green plains & hills) and 48 km thickened roots around +2400 m.
    let mut iso_base: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let t_m = tec.crust_thickness_km[i] * 1000.0;
            let rho_c = tec.crust_density[i];
            let buoyancy = t_m * ((MANTLE_DENSITY - rho_c) / MANTLE_DENSITY);
            // Compress excessive continental root contrast gently so shelves & plains are never cliff-walled cakes
            (buoyancy - 4620.0) * 0.62
        })
        .collect();

    // Margins were stretched & thinned when continents broke up, so they sink; the crust gets back
    // its full thickness, and rises, over a distance that varies from coast to coast.
    let hop_km = mesh.avg_edge_rad * params.planet.radius_km;
    let earth_km = 6371.0 / params.planet.radius_km;
    let mut margin_km = continents::hops_from(mesh, |i| !tec.is_continental[i]);
    for d in &mut margin_km {
        *d = (*d * hop_km * earth_km).min(4000.0);
    }
    smooth_field(mesh, &mut margin_km, 2);
    iso_base.par_iter_mut().enumerate().filter(|(i, _)| tec.is_continental[*i]).for_each(|(i, base)| {
        let varied = cont_noise.fbm(mesh.positions[i] + Vec3::new(4.7, 1.3, 8.2), 3, 2.6, 2.0, 0.5);
        let width_km = (230.0 * (1.5 * varied).exp()).min(380.0);
        *base -= MARGIN_DROP_M * (-margin_km[i] / width_km).exp();
    });

    let slope_passes: usize = match mesh.subdivision {
        0..=5 => 2,
        6 => 3,
        _ => 5,
    };
    smooth_field(mesh, &mut iso_base, slope_passes);

    // 2. Combine isostasy, active & paleo geological structures, and multi-scale 3D relief
    let mut elev: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let p = mesh.positions[i];
            let base = iso_base[i];

            let macro_warp = cont_noise.warped_fbm(p, 5, 2.1, 0.44 * rough.max(0.25));
            let ridge = ridge_noise.ridged(p, 5, 3.8, 2.1, 0.52);
            let micro = detail_noise.fbm(p, 4, 8.5, 2.1, 0.5);

            // Tectonic activity mask: active belts are sharpest, paleo-highlands & cratons have natural rolling relief
            let stress_act = (tec.boundary_stress[i].abs() * 1.2 + tec.shear_stress[i] * 0.55).clamp(0.0, 1.0);
            let orog_act = (tec.orogeny_lift_m[i] / 2200.0).clamp(0.0, 1.0);
            let paleo_act = (tec.paleo_relief_m[i].max(0.0) / 1100.0).clamp(0.0, 1.0);
            let hs_act = (tec.hotspot_lift_m[i] / 2400.0).clamp(0.0, 1.0);
            let youth_act = 1.0 - smoothstep(0.25, 0.85, tec.crust_age[i]);
            let activity = (stress_act.max(orog_act).max(hs_act) * 0.75
                + paleo_act * 0.35
                + youth_act * 0.18)
                .clamp(0.0, 1.0);

            // Age-modulated mountain prominence:
            // - Young active collisions/subductions: sharp soaring chains up to 5500–8000 m
            // - Old eroded paleo-belts (Appalachians/Urals): rounded 1600–2500 m ranges
            // - Continental lowlands & basins: stay naturally low (50–600 m)
            let youth_sharp = (1.0 - smoothstep(150.0, 1200.0, tec.crust_age_myr[i])) * 0.30 + 0.70;
            let orog_contrib = tec.orogeny_lift_m[i] * orogeny * (0.45 + 0.95 * ridge) * youth_sharp;
            let paleo_contrib = tec.paleo_relief_m[i] * (0.55 + 0.65 * ridge);
            let trench_contrib = tec.trench_depth_m[i] * (0.55 + 0.45 * orogeny);
            let hotspot_contrib = tec.hotspot_lift_m[i] * (0.78 + 0.35 * (micro * 0.5 + 0.5));

            // Natural baseline cratonic relief (hills, basins, escarpments) + sharp alpine ridges in active belts
            let macro_relief = macro_warp * (650.0 + 420.0 * rough) * (0.50 + 0.50 * activity);
            let ridge_relief = (ridge - 0.36) * 1150.0 * rough * (0.25 + 0.75 * activity);
            let micro_relief = micro * 280.0 * rough * (0.38 + 0.62 * activity);

            let height = base + orog_contrib + paleo_contrib + trench_contrib + hotspot_contrib + tec.swell_m[i] + macro_relief + ridge_relief + micro_relief;
            // Thick & light crust floats: far from the margins, hollows stay shallow.
            if !tec.is_continental[i] {
                return height;
            }
            let interior = smoothstep(60.0, 500.0, margin_km[i]);
            let usual = lerp(HOLLOWS_M.0, HOLLOWS_M.1, smoothstep(150.0, 800.0, margin_km[i]));
            let rise = INLAND_RISE_M * smoothstep(150.0, 1400.0, margin_km[i]);
            height + (usual - height).max(0.0) * lerp(0.40, 0.75, interior) + rise
        })
        .collect();

    // 3. Calibrate sea level so land area matches `params.planet.land_fraction`, or the drawing. Water comes from the
    // ocean: hollows it cannot reach stay land, where `lakes` fills them if it rains enough.
    let reached = continents::flood_levels(mesh, &elev, &tec.is_continental);
    let land_fraction = if tec.shore_km.is_empty() {
        params.planet.land_fraction
    } else {
        tec.shore_km.iter().filter(|&&d| d > 0.0).count() as f32 / n as f32
    };
    let sea_idx = ((1.0 - land_fraction) * (n - 1) as f32)
        .round()
        .clamp(0.0, (n - 1) as f32) as usize;
    let sea_level_offset_m = *reached.clone().select_nth_unstable_by(sea_idx, |a, b| a.total_cmp(b)).1;

    let mut land_norm = vec![0.0f32; n];
    let mut max_land = 1.0f32;
    for (e, &reached) in elev.iter_mut().zip(&reached) {
        // No ceiling: it would cut the highest chains into tables of equal altitude.
        *e = (*e - sea_level_offset_m).max(-10800.0);
        let pass = reached - sea_level_offset_m;
        if pass > 0.0 && pass > *e {
            // Rivers fill the hollows of continents with sediment, up to the pass water would leave by:
            // only the deepest ones keep a lake in their middle.
            let depth = pass - *e;
            let left = 0.5 * (depth - SEDIMENT_M).max(0.0);
            *e = (pass - left).max(0.5 + 3.0 * (-depth / 150.0).exp());
        }
    }
    if !tec.shore_km.is_empty() {
        drawing::hold_coast(mesh, &detail_noise, &tec.shore_km, &[], &tec.hotspot_lift_m, &mut elev);
    }
    pools::close_gulfs(mesh, params, &mut elev);
    for e in &mut elev {
        *e -= (*e - HEIGHTS.0).max(0.0) * (1.0 - HEIGHTS.1);
        max_land = e.max(max_land);
    }
    for i in 0..n {
        if elev[i] > 0.0 {
            land_norm[i] = (elev[i] / max_land).clamp(0.0, 1.0);
        }
    }

    ElevationState {
        elevation_m: elev,
        land_norm,
        sea_level_offset_m,
    }
}

fn assign_plates(
    mesh: &SphereMesh,
    centers: &[Vec3],
    plate_weights: &[f32],
    warp_noise: &Noise3D,
) -> Vec<u16> {
    let plate_count = centers.len();
    mesh.positions
        .par_iter()
        .map(|&p| {
            let warp = Vec3::new(
                warp_noise.fbm(p + Vec3::new(2.1, 4.3, 1.7), 3, 2.2, 2.0, 0.5),
                warp_noise.fbm(p + Vec3::new(7.4, 1.2, 6.5), 3, 2.2, 2.0, 0.5),
                warp_noise.fbm(p + Vec3::new(3.9, 8.6, 2.8), 3, 2.2, 2.0, 0.5),
            );
            let wp = (p + warp * 0.22).normalize();

            let mut best_plate = 0usize;
            let mut best_score = f32::NEG_INFINITY;
            for i in 0..plate_count {
                let cos_d = wp.dot(centers[i]).clamp(-1.0, 1.0);
                let dist = cos_d.acos() / plate_weights[i];
                let score = -dist;
                if score > best_score {
                    best_score = score;
                    best_plate = i;
                }
            }
            best_plate as u16
        })
        .collect()
}

/// Plates of all the cells next to any point at `reach` radians of each cell at most, and maybe of a few others: one bit
/// for each.
fn plates_around(mesh: &SphereMesh, plate_id: &[u16], reach: f32) -> Vec<u32> {
    assert!(plate_id.iter().all(|&p| p < 32));
    // No row of cells is that narrow.
    let rows = (reach / (0.6 * mesh.avg_edge_rad)) as usize + 3;
    sweep(mesh, plate_id.iter().map(|&p| 1 << p).collect(), rows, |_, own, nbs, _| nbs.into_iter().fold(*own, |all, nb| all | nb))
}

fn classify_boundaries(
    mesh: &SphereMesh,
    plate_id: &[u16],
    is_continental: &[bool],
    euler_poles: &[Vec3],
    plate_base_age: &[f32],
) -> (Vec<BoundaryType>, Vec<f32>, Vec<f32>, Vec<bool>, Vec<usize>) {
    let n = mesh.cell_count();
    let mut btype = vec![BoundaryType::None; n];
    let mut raw_stress = vec![0.0f32; n];
    let mut raw_shear = vec![0.0f32; n];
    let mut is_subducting = vec![false; n];
    let between = |i: &usize| mesh.neighbors_of(*i).iter().any(|&nb| plate_id[nb as usize] != plate_id[*i]);
    let boundary_cells: Vec<usize> = (0..n).into_par_iter().filter(between).collect();

    for &i in &boundary_cells {
        let p_i = plate_id[i] as usize;
        let c_i = is_continental[i];
        let pos_i = mesh.positions[i];
        let v_i = euler_poles[p_i].cross(pos_i);

        let mut conv_acc = 0.0f32;
        let mut shear_acc = 0.0f32;
        let mut count = 0.0f32;
        let mut other_cont = 0usize;
        let mut other_plate = p_i;

        for &nb in mesh.neighbors_of(i) {
            let j = nb as usize;
            let p_j = plate_id[j] as usize;
            if p_j != p_i {
                other_plate = p_j;
                if is_continental[j] {
                    other_cont += 1;
                }
                let pos_j = mesh.positions[j];
                let v_j = euler_poles[p_j].cross(pos_j);
                let rel_v = v_i - v_j;
                let dir_ij = (pos_j - pos_i).normalize();
                let conv = rel_v.dot(dir_ij);
                let tang = rel_v - dir_ij * conv;
                conv_acc += conv;
                shear_acc += tang.length();
                count += 1.0;
            }
        }

        let conv = (conv_acc / count.max(1.0)).clamp(-1.5, 1.5);
        let shear = (shear_acc / count.max(1.0)).clamp(0.0, 1.5);
        let other_is_cont = other_cont > 0;

        raw_stress[i] = conv;
        raw_shear[i] = shear;

        btype[i] = if shear > 1.45 * conv.abs() && shear > 0.16 {
            BoundaryType::Transform
        } else if conv > 0.08 {
            match (c_i, other_is_cont) {
                (true, true) => BoundaryType::Collision,
                (true, false) => {
                    is_subducting[i] = false;
                    BoundaryType::SubductionContinental
                }
                (false, true) => {
                    is_subducting[i] = true;
                    BoundaryType::SubductionContinental
                }
                (false, false) => {
                    is_subducting[i] = plate_base_age[p_i] >= plate_base_age[other_plate];
                    BoundaryType::SubductionOceanic
                }
            }
        } else if conv < -0.08 {
            if !c_i && !other_is_cont {
                BoundaryType::MidOceanRidge
            } else {
                BoundaryType::ContinentalRift
            }
        } else {
            BoundaryType::Transform
        };
    }

    (btype, raw_stress, raw_shear, is_subducting, boundary_cells)
}

pub(crate) fn smooth_field(mesh: &SphereMesh, field: &mut Vec<f32>, passes: usize) {
    let n = field.len();
    let mut next = vec![0.0f32; n];
    for _ in 0..passes {
        next.par_iter_mut().enumerate().for_each(|(i, out)| {
            let mut sum = field[i] * 2.0;
            let nbs = mesh.neighbors_of(i);
            for &nb in nbs {
                sum += field[nb as usize];
            }
            *out = sum / (2.0 + nbs.len() as f32);
        });
        std::mem::swap(field, &mut next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plate that `plates_around` leaves out brings nothing to the cell, see `carry_crust`.
    #[test]
    fn no_plate_comes_from_further_than_it_moves() {
        let mut rng = WorldSeed(3).stage("plates");
        for (level, reach) in [(5, 0.02f32), (5, 0.3), (6, 0.083)] {
            let mesh = SphereMesh::generate(level);
            let centers: Vec<Vec3> = (0..32).map(|_| rng.unit_sphere()).collect();
            let plate_id: Vec<u16> = mesh.positions.iter().map(|p| (0..32).max_by(|&a, &b| centers[a].dot(*p).total_cmp(&centers[b].dot(*p))).unwrap() as u16).collect();
            let around = plates_around(&mesh, &plate_id, reach);
            assert!(around.iter().map(|a| a.count_ones()).min().unwrap() < 4);
            for _ in 0..40 {
                // Cells on the equator of the axis go the furthest.
                let axis = rng.unit_sphere();
                for i in 0..mesh.cell_count() {
                    let (_, from) = mesh.sample_weights_from(mesh.positions[i].rotate_around(axis, reach).normalize(), i);
                    assert!(from.iter().all(|&(c, _)| around[i] >> plate_id[c] & 1 == 1), "cell {i} of level {level}");
                }
            }
        }
    }
}
