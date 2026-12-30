use rayon::prelude::*;
use crate::faults::FaultMap;
use crate::geology::{self, GeologyState};
use crate::lakes::LakeMap;
use crate::ocean::{self, OceanState};
use crate::rivers::RiverNetwork;
use crate::surface::{self, SurfaceState};
use crate::{atmosphere, erosion, stages, tectonics};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Instant;
use world_core::math::Vec3;
use world_core::{
    AtmoOceanState, ClimateState, ElevationState, ErosionTraces, HydroState, SphereMesh, StageTiming,
    TectonicState, WorldParams, WorldSeed, WorldStats,
};

fn compute_hash<T: Hash>(value: &T) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// Annual-mean climate over one relief. Its atmospheres are kept apart, so that changing only
/// temperature or humidity does not recompute the winds.
#[derive(Default)]
struct AnnualClimateCache {
    atmos: Option<(u64, Vec<Arc<AtmoOceanState>>)>,
    climate: Option<(u64, Arc<ClimateState>)>,
}

impl AnnualClimateCache {
    /// Returns `(key, climate, cache_hit)`. The key ignores the displayed season.
    /// `displayed` is the atmosphere of `params`'s own season on this relief, if already known.
    fn get(
        &mut self,
        mesh: &SphereMesh,
        seed: WorldSeed,
        params: &WorldParams,
        (elev_key, elevation): (u64, &ElevationState),
        ocean: &OceanState,
        dates: &[(f32, f32)],
        displayed: Option<&Arc<AtmoOceanState>>,
    ) -> (u64, Arc<ClimateState>, bool) {
        let mut year_params = params.clone();
        year_params.atmosphere.season_phase = 0.0;
        let atmo_key = compute_hash(&(
            elev_key,
            seed.0,
            params.planet.radius_km.to_bits(),
            params.planet.axial_tilt_deg.to_bits(),
            params.planet.rotation_hours.to_bits(),
            &year_params.atmosphere,
        ));
        let key = compute_hash(&(atmo_key, &params.climate));
        if let Some((k, v)) = &self.climate {
            if *k == key {
                return (key, Arc::clone(v), true);
            }
        }

        let season_params: Vec<WorldParams> = dates
            .iter()
            .map(|&(phase, _)| {
                let mut p = params.clone();
                p.atmosphere.season_phase = phase;
                p
            })
            .collect();
        if !matches!(&self.atmos, Some((k, _)) if *k == atmo_key) {
            let atmos = season_params
                .par_iter()
                .map(|p| match displayed {
                    Some(a) if p.atmosphere.season_phase == params.atmosphere.season_phase => Arc::clone(a),
                    _ => Arc::new(atmosphere::run_atmosphere_phase2(mesh, seed, p, elevation, ocean)),
                })
                .collect();
            self.atmos = Some((atmo_key, atmos));
        }
        let (_, atmos) = self.atmos.as_ref().unwrap();
        let samples: Vec<(ClimateState, f32)> = season_params
            .iter()
            .zip(atmos)
            .zip(dates)
            .map(|((p, atmo), &(_, weight))| (stages::run_climate(mesh, seed, p, elevation, atmo), weight))
            .collect();
        let climate = Arc::new(stages::average_climates(&samples, dates));
        self.climate = Some((key, Arc::clone(&climate)));
        (key, climate, false)
    }
}

/// Immutable snapshot of all simulation layers for rendering & inspection.
#[derive(Clone, Debug)]
pub struct WorldSnapshot {
    pub params: WorldParams,
    pub mesh: Arc<SphereMesh>,
    pub tectonics: Arc<TectonicState>,
    /// Pile of rocks under each cell.
    pub geology: Arc<GeologyState>,
    /// Trenches, ridges & transform faults of the sea floor, finer than the mesh.
    pub faults: Arc<FaultMap>,
    /// Tectonic relief before rain & river erosion.
    pub raw_elevation: Arc<ElevationState>,
    /// Final relief, carved by erosion.
    pub elevation: Arc<ElevationState>,
    /// Glacial valleys & river sediment left by erosion.
    pub traces: Arc<ErosionTraces>,
    pub hydro: Arc<HydroState>,
    /// River courses of the drainage network, as displayed.
    pub rivers: Arc<RiverNetwork>,
    /// Lakes held by the hollows of the relief.
    pub lakes: Arc<LakeMap>,
    /// Ocean circulation, averaged over the year.
    pub ocean: Arc<OceanState>,
    pub atmo_ocean: Arc<AtmoOceanState>,
    /// Climate of the displayed season.
    pub climate: Arc<ClimateState>,
    /// Climate averaged over a full orbit: drives biomes, vegetation, permanent ice & rivers.
    pub annual_climate: Arc<ClimateState>,
    /// Climate classes, biomes, soils, plants, ice & reefs.
    pub surface: Arc<SurfaceState>,
    pub stats: WorldStats,
}

/// Incremental, stage-cached planetary simulation pipeline.
/// Modifying downstream parameters (e.g. temperature or moisture) reuses upstream stages verbatim.
/// Modifying `drift_myr` reuses or extends the cached geological timeline instantaneously!
pub struct WorldPipeline {
    mesh_cache: Option<(u64, Arc<SphereMesh>)>,
    tec_history_cache: Option<(u64, tectonics::TectonicSim, Vec<Arc<TectonicState>>)>,
    elev_cache: Option<(u64, Arc<ElevationState>)>,
    hydro_cache: Option<(u64, (Arc<HydroState>, Arc<RiverNetwork>, Arc<LakeMap>))>,
    atmo_cache: Option<(u64, Arc<AtmoOceanState>)>,
    clim_cache: Option<(u64, Arc<ClimateState>)>,
    fault_cache: Option<(u64, Arc<FaultMap>)>,
    geology_cache: Option<(u64, Arc<GeologyState>)>,
    ocean_cache: Option<(u64, Arc<OceanState>)>,
    /// Year over the raw relief: provides the rain that drives erosion.
    rain_cache: AnnualClimateCache,
    /// Same over the half-eroded relief, when rain & relief are coupled twice.
    second_rain_cache: AnnualClimateCache,
    erosion_cache: Option<(u64, (Arc<ElevationState>, Arc<ErosionTraces>))>,
    /// Year over the eroded relief: drives biomes.
    annual_cache: AnnualClimateCache,
    surface_cache: Option<(u64, Arc<SurfaceState>)>,
}

impl Default for WorldPipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldPipeline {
    pub fn new() -> Self {
        Self {
            mesh_cache: None,
            tec_history_cache: None,
            elev_cache: None,
            hydro_cache: None,
            atmo_cache: None,
            clim_cache: None,
            fault_cache: None,
            geology_cache: None,
            ocean_cache: None,
            rain_cache: AnnualClimateCache::default(),
            second_rain_cache: AnnualClimateCache::default(),
            erosion_cache: None,
            annual_cache: AnnualClimateCache::default(),
            surface_cache: None,
        }
    }

    /// Runs the full pipeline, skipping any stage whose input hash matches its cached entry.
    pub fn generate(&mut self, raw_params: WorldParams) -> WorldSnapshot {
        let total_start = Instant::now();
        let params = raw_params.clamped();
        let seed = WorldSeed::from_str(&params.seed);
        let mut timings = Vec::with_capacity(10);

        // Stage 0: Geodesic Sphere Mesh
        let mesh_key = compute_hash(&params.mesh);
        let t0 = Instant::now();
        let (mesh, mesh_hit) = match &self.mesh_cache {
            Some((k, v)) if *k == mesh_key => (Arc::clone(v), true),
            _ => {
                let m = Arc::new(SphereMesh::generate(params.mesh.subdivision));
                self.mesh_cache = Some((mesh_key, Arc::clone(&m)));
                (m, false)
            }
        };
        timings.push(StageTiming {
            stage: "Maillage Sphérique".into(),
            duration_ms: t0.elapsed().as_secs_f32() * 1000.0,
            cache_hit: mesh_hit,
        });

        // Stage 1: Tectonics (Phase 1 — Time-Stepped Geodynamics with Timeline Cache)
        let tec_base_key = compute_hash(&(
            mesh_key,
            seed.0,
            params.planet.radius_km.to_bits(),
            // Sets how much continental crust there is.
            params.planet.land_fraction.to_bits(),
            // Tides raised on a tilted, spinning planet take part in the motion of plates.
            params.planet.axial_tilt_deg.to_bits(),
            params.planet.rotation_hours.to_bits(),
            params.tectonics.plate_count,
            params.tectonics.continental_ratio.to_bits(),
            params.tectonics.hotspot_count,
            params.tectonics.supercontinent_cycle.to_bits(),
            &params.sketch,
        ));
        let target_step = (params.tectonics.drift_myr / tectonics::STEP_MYR)
            .round()
            .clamp(0.0, 25.0) as usize;
        let tec_key = compute_hash(&(tec_base_key, target_step));

        let t1 = Instant::now();
        let (tectonics, tec_hit) = {
            let needs_reset = match &self.tec_history_cache {
                Some((k, _, _)) => *k != tec_base_key,
                None => true,
            };
            if needs_reset {
                let sim = tectonics::TectonicSim::new(&mesh, seed, &params);
                let s0 = Arc::new(sim.snapshot(&mesh, &params));
                self.tec_history_cache = Some((tec_base_key, sim, vec![s0]));
            }
            let (_, sim, history) = self.tec_history_cache.as_mut().unwrap();
            if target_step < history.len() {
                (Arc::clone(&history[target_step]), true)
            } else {
                while sim.step_index() < target_step {
                    sim.advance_step(&mesh, seed, &params);
                    history.push(Arc::new(sim.snapshot(&mesh, &params)));
                }
                (Arc::clone(&history[target_step]), false)
            }
        };
        timings.push(StageTiming {
            stage: format!("Tectonique ({} Ma)", target_step * tectonics::STEP_MYR as usize),
            duration_ms: t1.elapsed().as_secs_f32() * 1000.0,
            cache_hit: tec_hit,
        });

        // Stage 2: Elevation (Phase 1 — Airy Isostasy & Tectonically-Constrained Relief)
        let raw_key = compute_hash(&(
            tec_key,
            params.planet.land_fraction.to_bits(),
            params.tectonics.orogeny_strength.to_bits(),
            params.tectonics.relief_roughness.to_bits(),
        ));
        let t2 = Instant::now();
        let (raw_elevation, elev_hit) = match &self.elev_cache {
            Some((k, v)) if *k == raw_key => (Arc::clone(v), true),
            _ => {
                let s = Arc::new(tectonics::run_elevation_phase1(&mesh, seed, &params, &tectonics));
                self.elev_cache = Some((raw_key, Arc::clone(&s)));
                (s, false)
            }
        };
        let geology = match &self.geology_cache {
            Some((k, v)) if *k == raw_key => Arc::clone(v),
            _ => {
                let s = Arc::new(geology::run_geology(&mesh, seed, &tectonics, &raw_elevation));
                self.geology_cache = Some((raw_key, Arc::clone(&s)));
                s
            }
        };
        let faults = match &self.fault_cache {
            Some((k, v)) if *k == tec_key => Arc::clone(v),
            _ => {
                let s = Arc::new(FaultMap::build(&mesh, &tectonics));
                self.fault_cache = Some((tec_key, Arc::clone(&s)));
                s
            }
        };
        timings.push(StageTiming {
            stage: "Isostasie, Relief & Roches".into(),
            duration_ms: t2.elapsed().as_secs_f32() * 1000.0,
            cache_hit: elev_hit,
        });

        // Stage 3: Ocean circulation, driven by the annual-mean wind. Erosion keeps coastlines in
        // place, so the raw relief already bounds the basins.
        let mut year_params = params.clone();
        year_params.atmosphere.season_phase = 0.0;
        let ocean_key = compute_hash(&(
            raw_key,
            seed.0,
            params.planet.radius_km.to_bits(),
            params.planet.axial_tilt_deg.to_bits(),
            params.planet.rotation_hours.to_bits(),
            &year_params.atmosphere,
        ));
        let to = Instant::now();
        let (ocean, ocean_hit) = match &self.ocean_cache {
            Some((k, v)) if *k == ocean_key => (Arc::clone(v), true),
            _ => {
                let mut wind = vec![Vec3::ZERO; mesh.cell_count()];
                let seasons: Vec<atmosphere::Winds> = stages::RAIN_SAMPLES
                    .par_iter()
                    .map(|&(phase, _)| {
                        let mut season_params = year_params.clone();
                        season_params.atmosphere.season_phase = phase;
                        atmosphere::run_winds(&mesh, seed, &season_params, &raw_elevation)
                    })
                    .collect();
                for (season, (_, weight)) in seasons.iter().zip(stages::RAIN_SAMPLES) {
                    for (mean, v) in wind.iter_mut().zip(&season.wind_vec) {
                        *mean = *mean + *v * weight;
                    }
                }
                let tilt = params.planet.axial_tilt_deg;
                let s = Arc::new(ocean::run_ocean(&mesh, &params, &raw_elevation.elevation_m, &wind, |i| {
                    stages::latitude_temperature(tilt, mesh.lats[i])
                }));
                self.ocean_cache = Some((ocean_key, Arc::clone(&s)));
                (s, false)
            }
        };
        timings.push(StageTiming {
            stage: "Océan & Courants".into(),
            duration_ms: to.elapsed().as_secs_f32() * 1000.0,
            cache_hit: ocean_hit,
        });

        // Stage 4: Erosion by rivers, glaciers & rockfalls, fed by the annual rain falling on the raw
        // relief, then on the half-eroded one: new valleys let rain in, worn peaks cast less shadow.
        // Everything downstream (winds, climate, biomes) then runs on the eroded relief.
        let te = Instant::now();
        let eroding = params.erosion.strength > 0.0;
        let rain = eroding.then(|| {
            self.rain_cache
                .get(&mesh, seed, &params, (raw_key, &raw_elevation), &ocean, &stages::RAIN_SAMPLES, None)
        });
        let elev_key = match &rain {
            Some((rain_key, _, _)) => compute_hash(&(rain_key, &params.erosion)),
            None => raw_key,
        };
        let ((elevation, traces), erosion_hit) = match &self.erosion_cache {
            Some((k, v)) if *k == elev_key => (v.clone(), true),
            _ => {
                let raw = erosion::Eroded::untouched(&raw_elevation);
                let eroded = match &rain {
                    Some((_, climate, _)) if params.erosion.coupling_passes < 2 => {
                        erosion::run_erosion(&mesh, &params, (&geology, &raw_elevation), &raw, climate, 0..erosion::STEPS)
                    }
                    Some((rain_key, climate, _)) => {
                        let half = erosion::STEPS / 2;
                        let carved = erosion::run_erosion(&mesh, &params, (&geology, &raw_elevation), &raw, climate, 0..half);
                        let half_key = compute_hash(&(rain_key, &params.erosion, "half"));
                        let (_, climate, _) = self.second_rain_cache.get(
                            &mesh,
                            seed,
                            &params,
                            (half_key, &carved.elevation),
                            &ocean,
                            &stages::RAIN_SAMPLES,
                            None,
                        );
                        erosion::run_erosion(&mesh, &params, (&geology, &raw_elevation), &carved, &climate, half..erosion::STEPS)
                    }
                    None => raw,
                };
                let s = (Arc::new(eroded.elevation), Arc::new(eroded.traces));
                self.erosion_cache = Some((elev_key, s.clone()));
                (s, false)
            }
        };
        timings.push(StageTiming {
            stage: "Érosion (rivières, glaciers, éboulis)".into(),
            duration_ms: te.elapsed().as_secs_f32() * 1000.0,
            cache_hit: erosion_hit,
        });

        // Stage 5: Atmosphere & Air Currents (Phase 2 — Hadley/Ferrel/Polar cells, Geostrophic/Ekman winds, Orography & Advection)
        let atmo_key = compute_hash(&(
            elev_key,
            seed.0,
            params.planet.radius_km.to_bits(),
            params.planet.axial_tilt_deg.to_bits(),
            params.planet.rotation_hours.to_bits(),
            &params.atmosphere,
        ));
        let t4 = Instant::now();
        let (atmo_ocean, atmo_hit) = match &self.atmo_cache {
            Some((k, v)) if *k == atmo_key => (Arc::clone(v), true),
            _ => {
                let s = Arc::new(atmosphere::run_atmosphere_phase2(
                    &mesh,
                    seed,
                    &params,
                    &elevation,
                    &ocean,
                ));
                self.atmo_cache = Some((atmo_key, Arc::clone(&s)));
                (s, false)
            }
        };
        timings.push(StageTiming {
            stage: "Atmosphère & Vents (Phase 2)".into(),
            duration_ms: t4.elapsed().as_secs_f32() * 1000.0,
            cache_hit: atmo_hit,
        });

        // Stage 6: Climate
        let clim_key = compute_hash(&(elev_key, atmo_key, &params.climate, params.planet.radius_km.to_bits()));
        let t5 = Instant::now();
        let (climate, clim_hit) = match &self.clim_cache {
            Some((k, v)) if *k == clim_key => (Arc::clone(v), true),
            _ => {
                let s = Arc::new(stages::run_climate(&mesh, seed, &params, &elevation, &atmo_ocean));
                self.clim_cache = Some((clim_key, Arc::clone(&s)));
                (s, false)
            }
        };
        timings.push(StageTiming {
            stage: "Climat".into(),
            duration_ms: t5.elapsed().as_secs_f32() * 1000.0,
            cache_hit: clim_hit,
        });

        // Stage 7: Annual-mean climate (independent of the displayed season)
        let ta = Instant::now();
        let (annual_clim_key, annual_climate, annual_hit) = self.annual_cache.get(
            &mesh,
            seed,
            &params,
            (elev_key, &elevation),
            &ocean,
            &stages::ANNUAL_SAMPLES,
            Some(&atmo_ocean),
        );
        timings.push(StageTiming {
            stage: "Climat annuel".into(),
            duration_ms: ta.elapsed().as_secs_f32() * 1000.0,
            cache_hit: annual_hit,
        });

        // Stage 8: Hydrology & rivers, fed by the annual rain of the final relief
        let hydro_key = compute_hash(&(elev_key, annual_clim_key));
        let t3 = Instant::now();
        let ((hydro, rivers, lakes), hydro_hit) = match &self.hydro_cache {
            Some((k, v)) if *k == hydro_key => (v.clone(), true),
            _ => {
                let (hydro, rivers, lakes) = stages::run_hydro(&mesh, &params, &tectonics, &elevation, &annual_climate, &traces);
                let s = (Arc::new(hydro), Arc::new(rivers), Arc::new(lakes));
                self.hydro_cache = Some((hydro_key, s.clone()));
                (s, false)
            }
        };
        timings.push(StageTiming {
            stage: "Rivières & Lacs".into(),
            duration_ms: t3.elapsed().as_secs_f32() * 1000.0,
            cache_hit: hydro_hit,
        });

        // Stage 9: Climate classes, biomes, soils, ice & reefs. Every input depends on the relief and
        // the climate of the year only.
        let t6 = Instant::now();
        let (surface, surface_hit) = match &self.surface_cache {
            Some((k, v)) if *k == hydro_key => (Arc::clone(v), true),
            _ => {
                let s = Arc::new(surface::run_surface(&surface::Inputs {
                    mesh: &mesh,
                    params: &params,
                    tectonics: &tectonics,
                    elevation: &elevation,
                    climate: &annual_climate,
                    hydro: &hydro,
                    rivers: &rivers,
                    lakes: &lakes,
                    ocean: &ocean,
                }));
                self.surface_cache = Some((hydro_key, Arc::clone(&s)));
                (s, false)
            }
        };
        timings.push(StageTiming {
            stage: "Biomes & Couches de surface".into(),
            duration_ms: t6.elapsed().as_secs_f32() * 1000.0,
            cache_hit: surface_hit,
        });

        let stats = compute_stats(&mesh, &params, &elevation, &climate, timings, total_start.elapsed().as_secs_f32() * 1000.0);

        WorldSnapshot {
            params,
            mesh,
            tectonics,
            geology,
            faults,
            raw_elevation,
            elevation,
            traces,
            hydro,
            rivers,
            lakes,
            ocean,
            atmo_ocean,
            climate,
            annual_climate,
            surface,
            stats,
        }
    }
}

fn compute_stats(
    mesh: &SphereMesh,
    params: &WorldParams,
    elev: &ElevationState,
    clim: &ClimateState,
    stages: Vec<StageTiming>,
    total_ms: f32,
) -> WorldStats {
    let n = mesh.cell_count();
    let mut land = 0usize;
    let mut min_e = f32::MAX;
    let mut max_e = f32::MIN;
    let mut temp_sum = 0.0f64;
    let mut moist_sum = 0.0f64;
    let mut land_moist_count = 0usize;

    for i in 0..n {
        let e = elev.elevation_m[i];
        if e > 0.0 {
            land += 1;
            moist_sum += clim.moisture[i] as f64;
            land_moist_count += 1;
        }
        if e < min_e {
            min_e = e;
        }
        if e > max_e {
            max_e = e;
        }
        temp_sum += clim.temperature_c[i] as f64;
    }

    WorldStats {
        cell_count: n,
        triangle_count: mesh.triangles.len(),
        avg_cell_km: mesh.avg_edge_rad * params.planet.radius_km,
        land_fraction: land as f32 / n.max(1) as f32,
        min_elevation_m: min_e,
        max_elevation_m: max_e,
        mean_temp_c: (temp_sum / n.max(1) as f64) as f32,
        mean_moisture: if land_moist_count > 0 {
            (moist_sum / land_moist_count as f64) as f32
        } else {
            0.0
        },
        total_ms,
        stages,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_cache_skips_unchanged_stages() {
        let mut pipe = WorldPipeline::new();
        let mut params = WorldParams::default();
        params.mesh.subdivision = 4;
        params.erosion.strength = 0.0; // With erosion, climate feeds back on the relief.

        let snap1 = pipe.generate(params.clone());
        assert!(snap1.stats.stages.iter().all(|s| !s.cache_hit));

        // Tweak only climate temperature offset -> upstream 6 stages must be cache hits.
        params.climate.temp_offset_c = 5.0;
        let snap2 = pipe.generate(params.clone());
        assert!(snap2.stats.stages[0].cache_hit, "Mesh should hit cache");
        assert!(snap2.stats.stages[1].cache_hit, "Tectonics should hit cache");
        assert!(snap2.stats.stages[2].cache_hit, "Elevation should hit cache");
        assert!(snap2.stats.stages[3].cache_hit, "Ocean should hit cache");
        assert!(snap2.stats.stages[4].cache_hit, "Erosion should hit cache");
        assert!(snap2.stats.stages[5].cache_hit, "AtmoOcean should hit cache");
        assert!(!snap2.stats.stages[6].cache_hit, "Climate should recompute");
        assert!(!snap2.stats.stages[7].cache_hit, "Annual climate should recompute");
        assert!(!snap2.stats.stages[8].cache_hit, "Rivers should recompute");
        assert!(!snap2.stats.stages[9].cache_hit, "Biomes should recompute");
        assert!((snap2.stats.mean_temp_c - snap1.stats.mean_temp_c - 5.0).abs() < 0.1);
    }

    #[test]
    fn generation_is_deterministic() {
        let mut p1 = WorldPipeline::new();
        let mut p2 = WorldPipeline::new();
        let mut params = WorldParams::default();
        params.mesh.subdivision = 4;
        params.seed = "deterministic-check".into();

        let s1 = p1.generate(params.clone());
        let s2 = p2.generate(params);
        assert_eq!(s1.elevation.elevation_m, s2.elevation.elevation_m);
        assert_eq!(s1.surface.cells, s2.surface.cells);
    }

    #[test]
    fn highest_summits_are_not_cut_flat() {
        let mut params = WorldParams::default();
        params.mesh.subdivision = 6;
        params.tectonics.orogeny_strength = 2.0;
        params.tectonics.drift_myr = 210.0;
        let mesh = SphereMesh::generate(params.mesh.subdivision);
        for name in ["terra-001", "beta"] {
            let seed = WorldSeed::from_str(name);
            let tec = tectonics::run_tectonics_phase1(&mesh, seed, &params);
            let mut elev = tectonics::run_elevation_phase1(&mesh, seed, &params, &tec).elevation_m;
            elev.sort_unstable_by(|a, b| b.total_cmp(a));
            assert!(elev[0] > 9200.0, "{name}: strong orogeny only reaches {:.0} m", elev[0]);
            assert!(elev[..20].windows(2).all(|w| w[0] > w[1]), "{name}: summits share one altitude: {:?}", &elev[..20]);
        }
    }

    #[test]
    fn phase1_geodynamics_invariants() {
        let mut pipe = WorldPipeline::new();
        let mut params = WorldParams::default();
        params.mesh.subdivision = 5;
        params.tectonics.hotspot_count = 6;
        params.tectonics.drift_myr = 100.0;

        let snap = pipe.generate(params.clone());
        let tec = &snap.tectonics;

        // Continental crust is thicker and less dense than oceanic crust
        let mut max_cont_thick = 0.0f32;
        let mut min_ocean_thick = f32::MAX;
        let mut max_hotspot = 0.0f32;
        let mut min_trench = 0.0f32;
        let mut max_orog = 0.0f32;
        for i in 0..snap.mesh.cell_count() {
            if tec.is_continental[i] {
                max_cont_thick = max_cont_thick.max(tec.crust_thickness_km[i]);
            } else {
                min_ocean_thick = min_ocean_thick.min(tec.crust_thickness_km[i]);
            }
            max_hotspot = max_hotspot.max(tec.hotspot_lift_m[i]);
            min_trench = min_trench.min(tec.trench_depth_m[i]);
            max_orog = max_orog.max(tec.orogeny_lift_m[i]);
        }
        assert!(max_cont_thick > 35.0, "Expected thickened continental crust");
        assert!(min_ocean_thick < 10.0, "Expected thin oceanic crust");
        assert!(max_hotspot > 500.0, "Expected mantle plume hotspot uplift");
        assert!(min_trench < -300.0, "Expected subduction trenches or rifts");
        assert!(max_orog > 2200.0, "Expected strong orogenic mountain uplift, got {max_orog}");

        // Verify realistic Earth-like mountain hypsometry (1800–8000 m peaks + low plains!)
        let mut land_elevs: Vec<f32> = snap
            .elevation
            .elevation_m
            .iter()
            .copied()
            .filter(|&e| e > 0.0)
            .collect();
        land_elevs.sort_unstable_by(|a, b| a.total_cmp(b));
        let median_land = land_elevs[land_elevs.len() / 2];
        let max_land = *land_elevs.last().unwrap();
        let pct_over_1800 =
            land_elevs.iter().filter(|&&e| e >= 1800.0).count() as f32 / land_elevs.len() as f32;
        println!(
            "[Phase 1 Hypsometry @ 100 Ma] median_land={:.0}m, max_land={:.0}m, >1800m={:.1}%, max_orog={:.0}m",
            median_land,
            max_land,
            pct_over_1800 * 100.0,
            max_orog
        );
        assert!(
            max_land >= 3800.0 && max_land <= 9200.0,
            "Expected high alpine/Himalayan peaks (3800–9200 m), got {max_land:.0} m"
        );
        assert!(
            pct_over_1800 >= 0.03,
            "Expected >= 3% of land above 1800 m, got {:.1}%",
            pct_over_1800 * 100.0
        );
        assert!(
            median_land < 1800.0,
            "Expected lowland/hill median (< 1800 m, not a flat cake), got {median_land:.0} m"
        );

        // Scrubbing backward in geological time (100 Ma -> 40 Ma) must hit the timeline cache!
        let mut earlier = params.clone();
        earlier.tectonics.drift_myr = 40.0;
        let snap_earlier = pipe.generate(earlier);
        assert!(snap_earlier.stats.stages[1].cache_hit, "Earlier time step should hit timeline cache");
        assert_ne!(snap_earlier.tectonics.plate_id, snap.tectonics.plate_id, "Plates should drift over time");

        // Setting hotspot_count = 0 must zero hotspot lift and hit mesh cache
        params.tectonics.hotspot_count = 0;
        let snap2 = pipe.generate(params);
        assert!(snap2.stats.stages[0].cache_hit, "Mesh should hit cache");
        assert!(!snap2.stats.stages[1].cache_hit, "Tectonics should recompute");
        assert!(snap2.tectonics.hotspot_lift_m.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn phase2_atmosphere_invariants() {
        let mut pipe = WorldPipeline::new();
        let mut params = WorldParams::default();
        params.mesh.subdivision = 5;
        params.atmosphere.season_phase = 0.0;

        let snap = pipe.generate(params.clone());
        let atmo = &snap.atmo_ocean;

        // Pressure must span realistic lows and highs around 1013 hPa
        let min_p = atmo.pressure_hpa.iter().copied().fold(f32::MAX, f32::min);
        let max_p = atmo.pressure_hpa.iter().copied().fold(f32::MIN, f32::max);
        assert!(min_p < 1008.0 && min_p > 955.0, "Unexpected min pressure: {min_p}");
        assert!(max_p > 1018.0 && max_p < 1060.0, "Unexpected max pressure: {max_p}");

        // Verify Trade Winds (10-24° lat) blow westward on average and Westerlies (38-55° lat) blow eastward
        let mut trade_u = 0.0f64;
        let mut trade_n = 0usize;
        let mut west_u = 0.0f64;
        let mut west_n = 0usize;
        for i in 0..snap.mesh.cell_count() {
            let lat_deg = snap.mesh.lats[i].abs().to_degrees();
            let (east, _) = snap.mesh.positions[i].tangent_basis();
            let u = atmo.wind_vec[i].dot(east) as f64;
            if lat_deg > 10.0 && lat_deg < 24.0 {
                trade_u += u;
                trade_n += 1;
            } else if lat_deg > 38.0 && lat_deg < 55.0 {
                west_u += u;
                west_n += 1;
            }
        }
        assert!(
            trade_u / (trade_n as f64) < -0.5,
            "Expected westward trade winds, got mean u = {}",
            trade_u / (trade_n as f64)
        );
        assert!(
            west_u / (west_n as f64) > 0.5,
            "Expected eastward westerlies, got mean u = {}",
            west_u / (west_n as f64)
        );

        // Changing season_phase must hit cache on Stages 0..4 and recompute Stages 5..6 only:
        // annual climate, rivers & biomes do not depend on the displayed season
        params.atmosphere.season_phase = 1.0;
        let snap_summer = pipe.generate(params);
        assert!(snap_summer.stats.stages[0].cache_hit);
        assert!(snap_summer.stats.stages[1].cache_hit);
        assert!(snap_summer.stats.stages[2].cache_hit);
        assert!(snap_summer.stats.stages[3].cache_hit);
        assert!(snap_summer.stats.stages[4].cache_hit);
        assert!(!snap_summer.stats.stages[5].cache_hit);
        assert!(!snap_summer.stats.stages[6].cache_hit);
        assert!(snap_summer.stats.stages[7].cache_hit);
        assert!(snap_summer.stats.stages[8].cache_hit);
        assert!(snap_summer.stats.stages[9].cache_hit);
    }

    fn at(tilt: f32, season: f32) -> WorldParams {
        let mut p = WorldParams::default();
        p.mesh.subdivision = 5;
        p.planet.axial_tilt_deg = tilt;
        p.atmosphere.season_phase = season;
        p
    }

    #[test]
    fn no_axial_tilt_means_no_seasons() {
        let mut pipe = WorldPipeline::new();
        let equinox = pipe.generate(at(0.0, 0.0));
        for season in [-1.0, 1.0] {
            let s = pipe.generate(at(0.0, season));
            assert_eq!(s.climate.temperature_c, equinox.climate.temperature_c);
            assert_eq!(s.climate.moisture, equinox.climate.moisture);
            assert_eq!(s.atmo_ocean.pressure_hpa, equinox.atmo_ocean.pressure_hpa);
            assert_eq!(s.atmo_ocean.wind_zone, equinox.atmo_ocean.wind_zone);
        }
    }

    #[test]
    fn more_tilt_warms_poles_over_the_year() {
        let mut pipe = WorldPipeline::new();
        let mut previous: Option<(f32, f32)> = None;
        for tilt in [0.0, 10.0, 23.4, 35.0, 45.0, 55.0] {
            let w = pipe.generate(at(tilt, 0.0));
            let (mut pole, mut pole_n, mut tropic, mut tropic_n) = (0.0f32, 0, 0.0f32, 0);
            for (i, &t) in w.annual_climate.temperature_c.iter().enumerate() {
                let lat = w.mesh.lats[i].abs().to_degrees();
                if lat > 75.0 {
                    pole += t;
                    pole_n += 1;
                } else if lat < 15.0 {
                    tropic += t;
                    tropic_n += 1;
                }
            }
            let now = (pole / pole_n as f32, tropic / tropic_n as f32);
            if let Some((last_pole, last_tropic)) = previous {
                assert!(now.0 > last_pole, "Poles should warm with tilt ({tilt}°): {last_pole} -> {}", now.0);
                assert!(now.1 < last_tropic, "Tropics should cool with tilt ({tilt}°): {last_tropic} -> {}", now.1);
            }
            previous = Some(now);
        }
    }

    #[test]
    fn biomes_do_not_depend_on_displayed_season() {
        // Fresh pipelines: this must hold by computation, not only through the cache.
        let summer = WorldPipeline::new().generate(at(23.4, 1.0));
        let winter = WorldPipeline::new().generate(at(23.4, -0.4));
        assert_eq!(summer.surface.cells, winter.surface.cells);
        assert_eq!(summer.annual_climate.temperature_c, winter.annual_climate.temperature_c);
        assert_ne!(summer.climate.temperature_c, winter.climate.temperature_c);
    }

    fn eroded_m(w: &WorldSnapshot) -> f32 {
        let (raw, cut) = (&w.raw_elevation.elevation_m, &w.elevation.elevation_m);
        let land: Vec<f32> = (0..raw.len()).filter(|&i| raw[i] > 0.0).map(|i| raw[i] - cut[i]).collect();
        land.iter().sum::<f32>() / land.len() as f32
    }

    #[test]
    fn erosion_carves_land_but_keeps_coastlines() {
        let mut pipe = WorldPipeline::new();
        let w = pipe.generate(at(23.4, 0.0));
        assert!(eroded_m(&w) > 20.0, "Rain should lower the land, got {} m", eroded_m(&w));
        for (raw, cut) in w.raw_elevation.elevation_m.iter().zip(&w.elevation.elevation_m) {
            assert!(cut.is_finite());
            assert_eq!(*raw > 0.0, *cut > 0.0, "Coastline moved: {raw} -> {cut}");
        }

        // Displayed season must not reshape the relief.
        let summer = WorldPipeline::new().generate(at(23.4, 1.0));
        assert_eq!(summer.elevation.elevation_m, w.elevation.elevation_m);

        let mut off = at(23.4, 0.0);
        off.erosion.strength = 0.0;
        let off = pipe.generate(off);
        assert_eq!(off.elevation.elevation_m, off.raw_elevation.elevation_m);
        // Climate is computed on the final relief, so it must differ once erosion is removed.
        assert_ne!(off.climate.temperature_c, w.climate.temperature_c);
        assert_ne!(off.climate.moisture, w.climate.moisture);
    }

    #[test]
    fn wetter_worlds_erode_more() {
        let mut pipe = WorldPipeline::new();
        let mut eroded = |moisture: f32| {
            let mut p = at(23.4, 0.0);
            p.climate.moisture_scale = moisture;
            eroded_m(&pipe.generate(p))
        };
        let (dry, normal, wet) = (eroded(0.4), eroded(1.0), eroded(1.8));
        assert!(dry < normal && normal < wet, "Expected {dry} < {normal} < {wet}");
    }

    #[test]
    fn rain_reaches_inland_alike_on_coarse_and_fine_meshes() {
        let land_rain = |subdivision: u32| {
            let mut p = at(23.4, 0.0);
            p.mesh.subdivision = subdivision;
            let w = WorldPipeline::new().generate(p);
            let land: Vec<usize> = (0..w.mesh.cell_count()).filter(|&i| w.elevation.elevation_m[i] > 0.0).collect();
            let rain = |&i: &usize| world_core::state::precipitation_mm(w.annual_climate.moisture[i]);
            land.iter().map(rain).sum::<f32>() / land.len() as f32
        };
        let (coarse, fine) = (land_rain(5), land_rain(7));
        assert!((300.0..1100.0).contains(&fine), "Mean rain on land: {fine} mm");
        // Coarse cells carry the damp air of coasts a little further inland.
        assert!((coarse / fine - 1.0).abs() < 0.25, "{coarse} mm vs {fine} mm");
    }

    #[test]
    fn mountains_cast_rain_shadows_and_continents_have_contrasted_seasons() {
        let mut p = at(23.4, 0.0);
        p.mesh.subdivision = 6;
        let w = WorldPipeline::new().generate(p);
        let c = &w.annual_climate;
        let mean = |value: &[f32], keep: &dyn Fn(usize) -> bool| {
            let v: Vec<f32> = (0..value.len()).filter(|&i| keep(i)).map(|i| value[i]).collect();
            assert!(v.len() > 20, "Too few cells: {}", v.len());
            v.iter().sum::<f32>() / v.len() as f32
        };
        let h = &w.elevation.elevation_m;
        let temperate = |i: usize| (30.0..60.0).contains(&w.mesh.lats[i].abs().to_degrees());
        let oro = &w.atmo_ocean.orographic_precip;
        let windward = mean(&c.moisture, &|i| h[i] > 300.0 && temperate(i) && oro[i] > 0.4);
        let lee = mean(&c.moisture, &|i| h[i] > 300.0 && temperate(i) && oro[i] < -0.4);
        assert!(windward > 1.5 * lee, "Windward {windward} vs lee {lee}");

        let coastal = |i: usize| w.mesh.neighbors_of(i).iter().any(|&nb| h[nb as usize] <= 0.0);
        let shore = mean(&c.thermal_range_c, &|i| h[i] > 0.0 && temperate(i) && coastal(i));
        let inland = mean(&c.thermal_range_c, &|i| {
            h[i] > 0.0 && temperate(i) && !w.mesh.neighbors_of(i).iter().any(|&nb| coastal(nb as usize) || h[nb as usize] <= 0.0)
        });
        let sea = mean(&c.thermal_range_c, &|i| h[i] <= 0.0 && temperate(i));
        assert!(sea < shore && shore + 3.0 < inland, "Sea {sea}, shore {shore}, inland {inland}");
    }

    #[test]
    fn glaciers_and_rockfalls_shape_the_relief() {
        let world = |glacial: f32, thermal: f32, passes: u32| {
            let mut p = at(23.4, 0.0);
            p.mesh.subdivision = 6;
            p.erosion.glacial = glacial;
            p.erosion.thermal = thermal;
            p.erosion.coupling_passes = passes;
            WorldPipeline::new().generate(p)
        };
        let full = world(1.0, 1.0, 2);
        let no_ice = world(0.0, 1.0, 2);
        assert!(no_ice.traces.glacial.iter().all(|&g| g == 0.0));
        assert!(!no_ice.rivers.fjord.iter().any(|&f| f), "Fjords need glaciers");
        assert!(full.rivers.fjord.iter().filter(|&&f| f).count() > 20, "Expected fjords");
        assert!(eroded_m(&full) > eroded_m(&no_ice), "Glaciers should lower the land");
        // Glaciers form in the cold; only their tongues reach milder valleys.
        let iced: Vec<f32> = (0..full.mesh.cell_count())
            .filter(|&i| full.traces.glacial[i] > 0.5)
            .map(|i| full.annual_climate.temperature_c[i])
            .collect();
        let mild = iced.iter().filter(|&&t| t > 9.0).count() as f32 / iced.len() as f32;
        assert!(mild < 0.05, "{mild} of glacial valleys lie in mild lands");

        // Slopes beyond the stable one get rarer.
        let steepest = |w: &WorldSnapshot| {
            let h = &w.elevation.elevation_m;
            let mut drops: Vec<f32> = (0..h.len())
                .filter(|&i| h[i] > 0.0)
                .map(|i| w.mesh.neighbors_of(i).iter().map(|&j| h[i] - h[j as usize].max(0.0)).fold(0.0, f32::max))
                .collect();
            drops.sort_by(|a, b| b.total_cmp(a));
            drops[drops.len() / 330]
        };
        // Only the finest mesh has slopes steep enough to crumble often.
        let fine = |thermal: f32| {
            let mut p = at(23.4, 0.0);
            p.mesh.subdivision = 7;
            p.erosion.thermal = thermal;
            steepest(&WorldPipeline::new().generate(p))
        };
        let (soft, hard) = (fine(1.0), fine(0.0));
        assert!(soft < 0.97 * hard, "Rockfalls should soften cliffs: {soft} vs {hard}");
        assert_ne!(world(1.0, 1.0, 1).elevation.elevation_m, full.elevation.elevation_m);
    }

    #[test]
    fn every_river_reaches_the_sea() {
        let w = WorldPipeline::new().generate(at(23.4, 0.0));
        let h = &w.elevation.elevation_m;
        let net = erosion::route_drainage(&w.mesh, h, &[]);
        assert_eq!(net.order.len(), h.iter().filter(|&&e| e > 0.0).count());
        let mut reaches_sea: Vec<bool> = h.iter().map(|&e| e <= 0.0).collect();
        for &c in &net.order {
            reaches_sea[c as usize] = reaches_sea[net.receiver[c as usize] as usize];
        }
        assert!(reaches_sea.iter().all(|&ok| ok));
    }
}
