use rayon::prelude::*;
use crate::atmosphere::Winds;
use crate::faults::FaultMap;
use crate::geology::{self, GeologyState};
use crate::lakes::LakeMap;
use crate::ocean::{self, OceanState};
use crate::ponds::Ponds;
use crate::refine::{fine_mesh, wide_mesh, Drawn, Refiner};
use crate::retouch::{retouch, Retouched};
use crate::painted;
use crate::rivers::{RiverNetwork, Workings};
use crate::stop::Stopper;
use crate::surface::{self, SurfaceState};
use crate::{atmosphere, erosion, stages, stop, tectonics};
use std::any::Any;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::panic::resume_unwind;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use world_core::math::Vec3;
use world_core::{
    AtmoOceanState, ClimateState, ElevationState, ErosionTraces, Hand, HydroState, SphereMesh, StageTiming, Stroke,
    TectonicState, WorldParams, WorldSeed, WorldStats,
};

fn compute_hash<T: Hash>(value: &T) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// Key of all that follows from the relief & the climate of the year, once changed by hand.
fn water_key(elev_key: u64, annual_key: u64, params: &WorldParams) -> u64 {
    compute_hash(&(elev_key, annual_key, params.sketch.as_ref().and_then(|s| s.biomes()), params.ground_edits()))
}

/// Annual-mean climate over one relief. Its atmospheres are kept apart, so that changing only
/// temperature or humidity does not recompute the winds.
#[derive(Default)]
struct AnnualClimateCache {
    atmos: Option<(u64, Vec<Arc<AtmoOceanState>>)>,
    climate: Option<(u64, Arc<ClimateState>)>,
}

impl AnnualClimateCache {
    /// Air at each of `dates`, which the season of `params` has no part in, and its key. `winds` are theirs if already known.
    fn airs(
        &mut self,
        mesh: &SphereMesh,
        seed: WorldSeed,
        params: &WorldParams,
        (elev_key, elevation): (u64, &ElevationState),
        ocean: &OceanState,
        dates: &[(f32, f32)],
        winds: Option<Winds<4>>,
    ) -> (u64, &[Arc<AtmoOceanState>]) {
        let mut year_params = params.clone();
        year_params.atmosphere.season_phase = 0.0;
        let key = compute_hash(&(
            elev_key,
            seed.0,
            params.planet.radius_km.to_bits(),
            params.planet.axial_tilt_deg.to_bits(),
            params.planet.rotation_hours.to_bits(),
            &year_params.atmosphere,
        ));
        if !matches!(&self.atmos, Some((k, _)) if *k == key) {
            let phases: Vec<f32> = dates.iter().map(|d| d.0).collect();
            let atmos = atmosphere::run_atmosphere_phase2(mesh, seed, params, elevation, ocean, &phases, winds);
            self.atmos = Some((key, atmos.into_iter().map(Arc::new).collect()));
        }
        (key, &self.atmos.as_ref().unwrap().1)
    }

    /// Returns `(key, climate, cache_hit)`, from the air at each of `dates`.
    fn get(
        &mut self,
        mesh: &SphereMesh,
        seed: WorldSeed,
        params: &WorldParams,
        relief: (u64, &ElevationState),
        ocean: &OceanState,
        dates: &[(f32, f32)],
        winds: Option<Winds<4>>,
    ) -> (u64, Arc<ClimateState>, bool) {
        let (atmo_key, atmos) = self.airs(mesh, seed, params, relief, ocean, dates, winds);
        let key = compute_hash(&(atmo_key, &params.climate));
        let atmos = atmos.to_vec();
        if let Some((k, v)) = &self.climate {
            if *k == key {
                return (key, Arc::clone(v), true);
            }
        }
        let climates = stages::run_climates(mesh, seed, params, relief.1, dates.iter().zip(&atmos).map(|(d, air)| (d.0, &**air)));
        let samples: Vec<(ClimateState, f32)> = climates.into_iter().zip(dates.iter().map(|d| d.1)).collect();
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
    /// The mesh on which plates moved, and all they left there: `mesh` & `tectonics` unless these are finer.
    pub plate_mesh: Arc<SphereMesh>,
    pub plates: Arc<TectonicState>,
    /// Pile of rocks under each cell.
    pub geology: Arc<GeologyState>,
    /// Trenches, ridges & transform faults of the sea floor, finer than the mesh. Filed by cells of `plate_mesh`.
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
    /// What was changed by hand. Rivers & lakes follow a little later: they know `rivers.coast.hand`.
    pub hand: Arc<Hand>,
    /// Lakes painted since, until rivers know them.
    pub ponds: Arc<Ponds>,
    pub stats: WorldStats,
}

impl WorldSnapshot {
    /// The same world with other changes made by hand, but for its rivers & lakes. Climates hold the ground as it was
    /// before any.
    pub fn with_edits(&self, edits: Vec<Stroke>) -> Self {
        let params = WorldParams { edits, ..self.params.clone() }.clamped();
        let hand = Hand::new(&params.edits, WorldSeed::from_str(&params.seed), params.planet.radius_km);
        let ponds = Arc::new(if hand.moves == self.rivers.coast.hand.moves { Ponds::default() } else { Ponds::painted(&self.mesh, &self.rivers, &hand) });
        Self { hand: Arc::new(hand), ponds, params, ..self.clone() }
    }

    /// Whether it stands on wider cells than its settings ask for.
    pub fn is_draft(&self) -> bool {
        self.params.mesh.subdivision > 7 && self.mesh.avg_edge_rad >= crate::refine::BROAD_RAD
    }

    /// Whether rivers & lakes have yet to follow the last changes made by hand.
    pub fn water_is_late(&self) -> bool {
        self.hand.moves != self.rivers.coast.hand.moves
    }
}

/// Last result of a stage, and what it was made from.
struct Kept<T>(Option<(u64, T)>);

impl<T: Clone> Kept<T> {
    fn holds(&self, key: u64) -> bool {
        self.0.as_ref().is_some_and(|(k, _)| *k == key)
    }

    /// The result for `key`, and whether it was there already.
    fn get(&mut self, key: u64, make: impl FnOnce() -> T) -> (T, bool) {
        match &self.0 {
            Some((k, v)) if *k == key => (v.clone(), true),
            _ => {
                // Frees the former one first: those of the finest mesh weigh up to 3 GB.
                self.0 = None;
                let made = make();
                self.0 = Some((key, made.clone()));
                (made, false)
            }
        }
    }
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self(None)
    }
}

/// Stages worked out on the finest mesh, see `refine`.
#[derive(Default)]
struct FineCaches {
    refiner: Kept<Arc<Refiner>>,
    tectonics: Kept<Arc<TectonicState>>,
    raw: Kept<(Arc<ElevationState>, Arc<GeologyState>)>,
    erosion: Kept<(Arc<ElevationState>, Arc<ErosionTraces>)>,
    ocean: Kept<Arc<OceanState>>,
    air: Kept<Arc<AtmoOceanState>>,
    climate: Kept<Arc<ClimateState>>,
    annual: Kept<Arc<ClimateState>>,
}

/// What is simulated on the cells of ~60 km at most, with the keys of its stages.
struct Regions {
    mesh: Arc<SphereMesh>,
    tectonics: Arc<TectonicState>,
    raw_elevation: Arc<ElevationState>,
    geology: Arc<GeologyState>,
    faults: Arc<FaultMap>,
    ocean: Arc<OceanState>,
    elevation: Arc<ElevationState>,
    traces: Arc<ErosionTraces>,
    atmo_ocean: Arc<AtmoOceanState>,
    climate: Arc<ClimateState>,
    annual_climate: Arc<ClimateState>,
    ocean_key: u64,
    elev_key: u64,
    atmo_key: u64,
    clim_key: u64,
    annual_key: u64,
}

impl Regions {
    /// Keys of the relief, the climate of the year & the rivers of the finest mesh, which these regions lead to.
    fn fine_keys(&self, params: &WorldParams) -> (u64, u64, u64) {
        let elev_key = compute_hash(&(self.annual_key, &params.erosion, "fine"));
        let annual_key = compute_hash(&(elev_key, self.annual_key));
        (elev_key, annual_key, water_key(elev_key, annual_key, params))
    }
}

/// Keys of all that comes before winds, known before anything is worked out.
#[derive(Clone, Copy)]
struct Keys {
    mesh: u64,
    /// The timeline of plates, and its step for the age wanted
    timeline: u64,
    step: usize,
    tectonics: u64,
    raw: u64,
}

impl Keys {
    fn of(params: &WorldParams) -> Self {
        let mesh = compute_hash(&params.mesh.subdivision.min(7));
        let timeline = compute_hash(&(
            mesh,
            WorldSeed::from_str(&params.seed).0,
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
            // Read in another way for cells of 10 km
            params.sketch.as_ref().map(|s| (s, params.mesh.subdivision > 7)),
        ));
        let step = (params.tectonics.drift_myr / tectonics::STEP_MYR)
            .round()
            .clamp(0.0, 25.0) as usize;
        let tectonics = compute_hash(&(timeline, step));
        let raw = compute_hash(&(
            tectonics,
            params.planet.land_fraction.to_bits(),
            params.tectonics.orogeny_strength.to_bits(),
            params.tectonics.relief_roughness.to_bits(),
        ));
        Self { mesh, timeline, step, tectonics, raw }
    }
}

/// What the finest relief starts from, sent as soon as the regions know it.
type News = (Sender<Arc<TectonicState>>, Sender<Arc<ElevationState>>);
type Told = (Receiver<Arc<TectonicState>>, Receiver<Arc<ElevationState>>);

/// Relief before erosion & rocks of the finest mesh.
struct Ground {
    refiner: Arc<Refiner>,
    tectonics: Arc<TectonicState>,
    raw: Arc<ElevationState>,
    geology: Arc<GeologyState>,
    /// See `Refiner::evened`, if there was time for it.
    even: Option<Vec<[f32; 1]>>,
    timings: Vec<StageTiming>,
}

/// Threads for what goes on beside the regions, whose many short loops would otherwise wait for the end of its long ones.
fn aside() -> &'static rayon::ThreadPool {
    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    // With as many as the processor runs, those of the regions would wait for their turn.
    POOL.get_or_init(|| rayon::ThreadPoolBuilder::new().num_threads((3 * rayon::current_num_threads()).div_ceil(4)).build().unwrap())
}

impl FineCaches {
    /// Works them out while the regions go on with winds & rain. `None` if `told` falls silent: nobody wants them any more.
    fn ground(&mut self, params: &WorldParams, keys: &Keys, told: Told) -> Option<Ground> {
        let timing = |stage: &str, spent: Duration, cache_hit: bool| StageTiming { stage: stage.into(), duration_ms: spent.as_secs_f32() * 1000.0, cache_hit };
        let known = self.raw.holds(keys.raw) && self.tectonics.holds(keys.tectonics);
        let pool = aside();
        thread::scope(|s| {
            let (found, isles) = channel();
            let drawn = (!known && Drawn::wanted(params)).then(|| s.spawn(move || pool.install(|| Drawn::new(params, found))));
            let isles = isles.recv().ok(); // the sketch is read by then: the rest is the work of two threads
            let clock = Instant::now();
            let seed = WorldSeed::from_str(&params.seed);
            let (refiner, hit) = self.refiner.get(seed.0, || Arc::new(pool.install(|| Refiner::new(seed))));
            let mut timings = vec![timing("Maillage de 10 km", clock.elapsed(), hit)];

            let wide_tec = told.0.recv().ok()?;
            let clock = Instant::now();
            let (tectonics, _) = self.tectonics.get(keys.tectonics, || Arc::new(pool.install(|| refiner.tectonics(isles.as_deref(), &wide_tec))));
            let spent = clock.elapsed();
            let wide_raw = told.1.recv().ok()?;
            stop::check();
            let clock = Instant::now();
            let ((raw, geology), hit) = self.raw.get(keys.raw, || {
                let rough_m = pool.install(|| refiner.relief(params, &tectonics, &wide_raw));
                // In the time that the coasts of a sketch take
                let provinces = drawn.is_some().then(|| pool.install(|| geology::provinces(&fine_mesh().mesh, seed, &tectonics)));
                let drawn = drawn.and_then(|d| d.join().unwrap_or_else(|why| resume_unwind(why)));
                pool.install(|| {
                    let raw = refiner.settled(params, drawn, &tectonics, &wide_tec, rough_m, wide_raw.sea_level_offset_m);
                    let geology = geology::run_geology(&fine_mesh().mesh, seed, &tectonics, &raw, provinces);
                    (Arc::new(raw), Arc::new(geology))
                })
            });
            timings.push(timing("Relief & Roches (10 km)", spent + clock.elapsed(), hit));
            let even = (!hit).then(|| pool.install(|| refiner.evened(&raw.elevation_m)));
            Some(Ground { refiner, tectonics, raw, geology, even, timings })
        })
    }
}

/// Last results of the stages on the cells of ~60 km at most.
#[derive(Default)]
struct RegionCaches {
    mesh: Option<(u64, Arc<SphereMesh>)>,
    /// Steps of the plates, and what those that were asked for show.
    timeline: Option<(u64, Vec<(tectonics::TectonicSim, Option<Arc<TectonicState>>)>)>,
    elev: Option<(u64, Arc<ElevationState>)>,
    atmo: Option<(u64, Arc<AtmoOceanState>)>,
    clim: Option<(u64, Arc<ClimateState>)>,
    fault: Option<(u64, Arc<FaultMap>)>,
    geology: Option<(u64, Arc<GeologyState>)>,
    ocean: Option<(u64, Arc<OceanState>)>,
    /// Year over the raw relief: provides the rain that drives erosion.
    rain: AnnualClimateCache,
    /// Same over the half-eroded relief, when rain & relief are coupled twice.
    second_rain: AnnualClimateCache,
    erosion: Option<(u64, (Arc<ElevationState>, Arc<ErosionTraces>))>,
    /// Year over the eroded relief: drives biomes.
    annual: AnnualClimateCache,
}

/// Incremental, stage-cached planetary simulation pipeline.
/// Modifying downstream parameters (e.g. temperature or moisture) reuses upstream stages verbatim.
/// Modifying `drift_myr` reuses or extends the cached geological timeline instantaneously!
#[derive(Default)]
pub struct WorldPipeline {
    regions: RegionCaches,
    fine: FineCaches,
    /// Climates of the year & the season under painted biomes
    painted_cache: [Kept<(Arc<ClimateState>, Arc<ClimateState>)>; 2],
    retouch_cache: [Kept<Arc<Retouched>>; 2],
    /// Those of the finest mesh are kept apart from the others.
    hydro_cache: [Kept<(Arc<HydroState>, Arc<RiverNetwork>, Arc<LakeMap>)>; 2],
    /// What these rivers were made from, for those that follow the next stroke. Its key ignores changes made by hand.
    workings_cache: [Option<(u64, Arc<RiverNetwork>, Workings)>; 2],
    surface_cache: [Kept<Arc<SurfaceState>>; 2],
    pub stopper: Stopper,
    /// Given the parts of a world that are over while the others are being made: whoever shows it may get them ready.
    pub ready: Option<Box<dyn Fn(Vec<Arc<dyn Any + Send + Sync>>) + Send>>,
}

impl WorldPipeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs the full pipeline, skipping any stage whose input hash matches its cached entry.
    pub fn generate(&mut self, raw_params: WorldParams) -> WorldSnapshot {
        self.make(raw_params, false).0
    }

    /// The same if it takes a few seconds; otherwise the world on cells of ~60 km, and `true`. Continents, climates &
    /// large rivers are those that `generate` then gives.
    pub fn draft(&mut self, raw_params: WorldParams) -> (WorldSnapshot, bool) {
        self.make(raw_params, true)
    }

    fn make(&mut self, raw_params: WorldParams, quick: bool) -> (WorldSnapshot, bool) {
        self.stopper.listen();
        let total_start = Instant::now();
        let params = raw_params.clamped();
        let mut timings = Vec::with_capacity(12);
        let keys = Keys::of(&params);
        let ((plates_known, plates), (relief_known, relief)) = (channel(), channel());
        let (news, told) = ((plates_known, relief_known), (plates, relief));
        let (regions, caches, stopper) = (&mut self.regions, &mut self.fine, self.stopper.clone());
        let (mut w, ground) = if params.mesh.subdivision > 7 && !quick {
            thread::scope(|s| {
                let ground = s.spawn(|| {
                    stopper.listen();
                    caches.ground(&params, &keys, told)
                });
                let w = regions.run(&params, &keys, news, &mut timings);
                (w, ground.join().unwrap_or_else(|why| resume_unwind(why)))
            })
        } else {
            let w = regions.run(&params, &keys, news, &mut timings);
            let (elev_key, _, hydro_key) = w.fine_keys(&params);
            let ready = params.mesh.subdivision > 7 && caches.raw.holds(keys.raw) && caches.erosion.holds(elev_key) && self.hydro_cache[1].holds(hydro_key);
            (w, if ready { caches.ground(&params, &keys, told) } else { None })
        };
        let (plate_mesh, plates, wide) = (Arc::clone(&w.mesh), Arc::clone(&w.tectonics), Arc::clone(&w.elevation));
        let fine = ground.is_some();
        if let Some(ground) = ground {
            w = self.refined(&params, w, ground, &mut timings);
        }

        // Biomes of the sketch
        if let Some((sketch, biomes)) = params.sketch.as_ref().and_then(|s| Some((s, s.biomes()?))) {
            let key = compute_hash(&(w.elev_key, w.annual_key, w.clim_key, biomes));
            let t = Instant::now();
            let ((year, season), cache_hit) = self.painted_cache[fine as usize].get(key, || {
                let (year, season) = painted::paint(&w.mesh, &w.elevation.elevation_m, (&plate_mesh, &wide.elevation_m), &params, sketch, &w.annual_climate, &w.climate);
                (Arc::new(year), Arc::new(season))
            });
            (w.annual_climate, w.climate) = (year, season);
            timings.push(StageTiming { stage: "Biomes peints".into(), duration_ms: t.elapsed().as_secs_f32() * 1000.0, cache_hit });
        }

        // What was changed by hand, on top of everything but water
        let edits = params.ground_edits();
        let hydro_key = water_key(w.elev_key, w.annual_key, &params);
        let mut climate = Arc::clone(&w.annual_climate);
        let touched = (!edits.is_empty()).then(|| {
            let make = || retouch(&w.mesh, &params, &edits, &w.elevation, &w.raw_elevation, &w.annual_climate);
            self.retouch_cache[fine as usize].get(hydro_key, || Arc::new(make())).0
        });
        if let Some(touched) = &touched {
            w.elevation = Arc::clone(&touched.elevation);
            w.raw_elevation = Arc::clone(&touched.raw_elevation);
            climate = Arc::clone(&touched.climate);
        }

        let ready = self.ready.as_deref().unwrap_or(&|_| ());
        ready(vec![
            w.mesh.clone(), w.tectonics.clone(), plate_mesh.clone(), plates.clone(), w.geology.clone(), w.faults.clone(), w.raw_elevation.clone(), w.elevation.clone(),
            w.traces.clone(), w.ocean.clone(), w.atmo_ocean.clone(), w.climate.clone(), w.annual_climate.clone(),
        ]);

        // Hydrology & rivers, fed by the annual rain of the final relief
        let t3 = Instant::now();
        let bare_key = water_key(w.elev_key, w.annual_key, &WorldParams { edits: Vec::new(), ..params.clone() });
        let workings = &mut self.workings_cache[fine as usize];
        let ((hydro, rivers, lakes), hydro_hit) = self.hydro_cache[fine as usize].get(hydro_key, || {
            let hand = touched.as_ref().map(|t| (&t.hand, &t.lifts[..]));
            // Those of another world leave their room first.
            workings.take_if(|d| d.0 != bare_key);
            let former = workings.as_ref().map(|(_, rivers, workings)| (&**rivers, workings));
            let (hydro, rivers, lakes, made) = stages::run_hydro(&w.mesh, &params, &w.tectonics, &w.elevation, &climate, &w.traces, hand, former);
            let rivers = Arc::new(rivers);
            *workings = Some((bare_key, Arc::clone(&rivers), made));
            (Arc::new(hydro), rivers, Arc::new(lakes))
        });
        ready(vec![rivers.clone(), hydro.clone(), lakes.clone()]);
        timings.push(StageTiming {
            stage: "Rivières & Lacs".into(),
            duration_ms: t3.elapsed().as_secs_f32() * 1000.0,
            cache_hit: hydro_hit,
        });

        // Climate classes, biomes, soils, ice & reefs. Every input depends on the relief and
        // the climate of the year only.
        let t6 = Instant::now();
        let (surface, surface_hit) = self.surface_cache[fine as usize].get(hydro_key, || {
            Arc::new(surface::run_surface(&surface::Inputs {
                mesh: &w.mesh,
                params: &params,
                tectonics: &w.tectonics,
                elevation: &w.elevation,
                climate: &climate,
                hydro: &hydro,
                rivers: &rivers,
                lakes: &lakes,
                ocean: &w.ocean,
            }))
        });
        ready(vec![surface.clone()]);
        timings.push(StageTiming {
            stage: "Biomes & Couches de surface".into(),
            duration_ms: t6.elapsed().as_secs_f32() * 1000.0,
            cache_hit: surface_hit,
        });

        let stats = compute_stats(&w.mesh, &params, &w.elevation, &w.climate, timings, total_start.elapsed().as_secs_f32() * 1000.0);
        let draft = params.mesh.subdivision > 7 && !fine;
        let hand = Arc::new(Hand::new(&params.edits, WorldSeed::from_str(&params.seed), params.planet.radius_km));
        let world = WorldSnapshot {
            params,
            mesh: w.mesh,
            tectonics: w.tectonics,
            plate_mesh,
            plates,
            geology: w.geology,
            faults: w.faults,
            raw_elevation: w.raw_elevation,
            elevation: w.elevation,
            traces: w.traces,
            hydro,
            rivers,
            lakes,
            ocean: w.ocean,
            atmo_ocean: w.atmo_ocean,
            climate: w.climate,
            annual_climate: w.annual_climate,
            surface,
            hand,
            ponds: Arc::default(),
            stats,
        };
        (world, draft)
    }

    /// Hands `w` over to the mesh of ~10 km, where erosion is worked out again on `ground`.
    fn refined(&mut self, params: &WorldParams, w: Regions, ground: Ground, timings: &mut Vec<StageTiming>) -> Regions {
        let fine = &mut self.fine;
        let Ground { refiner, tectonics, raw: raw_elevation, geology, even, timings: spent } = ground;
        timings.extend(spent);
        let mesh = Arc::clone(&fine_mesh().mesh);
        let mut clock = Instant::now();
        let mut done = |stage: &str, cache_hit: bool| {
            stop::check();
            timings.push(StageTiming { stage: stage.into(), duration_ms: clock.elapsed().as_secs_f32() * 1000.0, cache_hit });
            clock = Instant::now();
        };
        let mut wind = vec![Vec3::ZERO; w.mesh.cell_count()];
        for (air, (_, weight)) in self.regions.annual.atmos.iter().flat_map(|(_, airs)| airs).zip(stages::ANNUAL_SAMPLES) {
            for (mean, v) in wind.iter_mut().zip(&air.wind_vec) {
                *mean = *mean + *v * weight;
            }
        }
        let (elev_key, annual_key, _) = w.fine_keys(params);
        let coarse_h = &w.elevation.elevation_m;
        let ((elevation, traces), hit) = fine.erosion.get(elev_key, || {
            let raw = erosion::Eroded::untouched(&raw_elevation);
            if params.erosion.strength <= 0.0 {
                return (Arc::new(raw.elevation), Arc::new(raw.traces));
            }
            let climate = {
                // Erosion does not ask for the course of the year.
                let bare = ClimateState { cycle: Vec::new(), ..ClimateState::clone(&w.annual_climate) };
                let h = &raw_elevation.elevation_m;
                refiner.climates(params, [(&bare, &wind)], coarse_h, h, &even.unwrap_or_else(|| refiner.evened(h))).swap_remove(0)
            };
            let eroded = erosion::run_erosion(&mesh, params, (&geology, &raw_elevation), &raw, &climate, 0..erosion::STEPS);
            (Arc::new(eroded.elevation), Arc::new(eroded.traces))
        });
        done("Érosion (10 km)", hit);

        let h = &elevation.elevation_m;
        let clim_key = compute_hash(&(elev_key, w.clim_key));
        let (year, season) = ((&*w.annual_climate, &wind[..]), (&*w.climate, &w.atmo_ocean.wind_vec[..]));
        let hit = fine.annual.holds(annual_key);
        // Together, they take hardly longer than one of them.
        let mut made = match (hit, fine.climate.holds(clim_key)) {
            (true, true) => Vec::new(),
            (false, true) => refiner.climates(params, [year], coarse_h, h, &refiner.evened(h)),
            (true, false) => refiner.climates(params, [season], coarse_h, h, &refiner.evened(h)),
            (false, false) => refiner.climates(params, [year, season], coarse_h, h, &refiner.evened(h)),
        };
        let (climate, _) = fine.climate.get(clim_key, || Arc::new(made.pop().unwrap()));
        let (annual_climate, _) = fine.annual.get(annual_key, || Arc::new(made.pop().unwrap()));
        let (atmo_ocean, _) = fine.air.get(w.atmo_key, || Arc::new(refiner.air(&w.atmo_ocean)));
        let (ocean, _) = fine.ocean.get(compute_hash(&(elev_key, w.ocean_key)), || Arc::new(refiner.ocean(&w.ocean, coarse_h, h)));
        done("Climat (10 km)", hit);
        Regions { mesh, tectonics, raw_elevation, geology, ocean, elevation, traces, atmo_ocean, climate, annual_climate, elev_key, clim_key, annual_key, ..w }
    }
}

impl RegionCaches {
    /// Everything up to the climate of the year.
    fn run(&mut self, params: &WorldParams, keys: &Keys, news: News, timings: &mut Vec<StageTiming>) -> Regions {
        let seed = WorldSeed::from_str(&params.seed);

        // Stage 0: Geodesic Sphere Mesh
        let level = params.mesh.subdivision.min(7);
        let t0 = Instant::now();
        let (mesh, mesh_hit) = match &self.mesh {
            Some((k, v)) if *k == keys.mesh => (Arc::clone(v), true),
            _ => {
                let m = if level == 7 { Arc::clone(wide_mesh()) } else { Arc::new(SphereMesh::generate(level)) };
                self.mesh = Some((keys.mesh, Arc::clone(&m)));
                (m, false)
            }
        };
        timings.push(StageTiming {
            stage: "Maillage Sphérique".into(),
            duration_ms: t0.elapsed().as_secs_f32() * 1000.0,
            cache_hit: mesh_hit,
        });

        // Stage 1: Tectonics (Phase 1 — Time-Stepped Geodynamics with Timeline Cache)
        let target_step = keys.step;
        let t1 = Instant::now();
        let (tectonics, tec_hit) = {
            if !matches!(&self.timeline, Some((k, _)) if *k == keys.timeline) {
                let start = tectonics::TectonicSim::new(&mesh, seed, &params);
                self.timeline = Some((keys.timeline, vec![(start, None)]));
            }
            let steps = &mut self.timeline.as_mut().unwrap().1;
            let hit = target_step < steps.len();
            while steps.len() <= target_step {
                let mut sim = steps[steps.len() - 1].0.clone();
                sim.advance_step(&mesh, seed, &params);
                steps.push((sim, None));
            }
            let (sim, shown) = &mut steps[target_step];
            (Arc::clone(shown.get_or_insert_with(|| Arc::new(sim.snapshot(&mesh, &params)))), hit)
        };
        timings.push(StageTiming {
            stage: format!("Tectonique ({} Ma)", target_step * tectonics::STEP_MYR as usize),
            duration_ms: t1.elapsed().as_secs_f32() * 1000.0,
            cache_hit: tec_hit,
        });

        let _ = news.0.send(Arc::clone(&tectonics)); // maybe to nobody

        // Stage 2: Elevation (Phase 1 — Airy Isostasy & Tectonically-Constrained Relief)
        let raw_key = keys.raw;
        let t2 = Instant::now();
        let (raw_elevation, elev_hit, faults) = thread::scope(|s| {
            let faults = s.spawn(|| match &self.fault {
                Some((k, v)) if *k == keys.tectonics => Arc::clone(v),
                _ => {
                    let s = Arc::new(FaultMap::build(&mesh, &tectonics));
                    self.fault = Some((keys.tectonics, Arc::clone(&s)));
                    s
                }
            });
            let (raw_elevation, elev_hit) = match &self.elev {
                Some((k, v)) if *k == raw_key => (Arc::clone(v), true),
                _ => {
                    let s = Arc::new(tectonics::run_elevation_phase1(&mesh, seed, &params, &tectonics));
                    self.elev = Some((raw_key, Arc::clone(&s)));
                    (s, false)
                }
            };
            (raw_elevation, elev_hit, faults.join().unwrap_or_else(|why| resume_unwind(why)))
        });
        let _ = news.1.send(Arc::clone(&raw_elevation));
        let geology = match &self.geology {
            Some((k, v)) if *k == raw_key => Arc::clone(v),
            _ => {
                let s = Arc::new(geology::run_geology(&mesh, seed, &tectonics, &raw_elevation, None));
                self.geology = Some((raw_key, Arc::clone(&s)));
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
        let mut raw_winds = None;
        let (ocean, ocean_hit) = match &self.ocean {
            Some((k, v)) if *k == ocean_key => (Arc::clone(v), true),
            _ => {
                let winds = atmosphere::run_winds(&mesh, seed, &params, &raw_elevation, std::array::from_fn(|k| stages::RAIN_SAMPLES.get(k).map_or(0.0, |d| d.0)));
                let wind = winds.mean(&stages::RAIN_SAMPLES.map(|d| d.1));
                raw_winds = Some(winds);
                let tilt = params.planet.axial_tilt_deg;
                let s = Arc::new(ocean::run_ocean(&mesh, &params, &raw_elevation.elevation_m, &wind, |i| {
                    stages::latitude_temperature(tilt, mesh.lats[i])
                }));
                self.ocean = Some((ocean_key, Arc::clone(&s)));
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
            self.rain
                .get(&mesh, seed, &params, (raw_key, &raw_elevation), &ocean, &stages::RAIN_SAMPLES, raw_winds)
        });
        let elev_key = match &rain {
            Some((rain_key, _, _)) => compute_hash(&(rain_key, &params.erosion)),
            None => raw_key,
        };
        let ((elevation, traces), erosion_hit) = match &self.erosion {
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
                        let (_, climate, _) = self.second_rain.get(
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
                self.erosion = Some((elev_key, s.clone()));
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
        let (atmo_ocean, atmo_hit) = match &self.atmo {
            Some((k, v)) if *k == atmo_key => (Arc::clone(v), true),
            _ => {
                let season = params.atmosphere.season_phase;
                let s = match stages::ANNUAL_SAMPLES.iter().position(|d| d.0 == season) {
                    // Part of the year that comes next
                    Some(k) => Arc::clone(&self.annual.airs(&mesh, seed, &params, (elev_key, &elevation), &ocean, &stages::ANNUAL_SAMPLES, None).1[k]),
                    None => Arc::new(atmosphere::run_atmosphere_phase2(&mesh, seed, &params, &elevation, &ocean, &[season], None).swap_remove(0)),
                };
                self.atmo = Some((atmo_key, Arc::clone(&s)));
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
        let (climate, clim_hit) = match &self.clim {
            Some((k, v)) if *k == clim_key => (Arc::clone(v), true),
            _ => {
                let season = std::iter::once((params.atmosphere.season_phase, &*atmo_ocean));
                let s = Arc::new(stages::run_climates(&mesh, seed, &params, &elevation, season).swap_remove(0));
                self.clim = Some((clim_key, Arc::clone(&s)));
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
        let (annual_clim_key, annual_climate, annual_hit) = self.annual.get(
            &mesh,
            seed,
            &params,
            (elev_key, &elevation),
            &ocean,
            &stages::ANNUAL_SAMPLES,
            None,
        );
        timings.push(StageTiming {
            stage: "Climat annuel".into(),
            duration_ms: ta.elapsed().as_secs_f32() * 1000.0,
            cache_hit: annual_hit,
        });

        Regions {
            mesh,
            tectonics,
            raw_elevation,
            geology,
            faults,
            ocean,
            elevation,
            traces,
            atmo_ocean,
            climate,
            annual_climate,
            ocean_key,
            elev_key,
            atmo_key,
            clim_key,
            annual_key: annual_clim_key,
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
    let h = &elev.elevation_m;
    let (min_e, max_e) = h.par_iter().fold(|| (f32::MAX, f32::MIN), |(a, b), &e| (a.min(e), b.max(e))).reduce(|| (f32::MAX, f32::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
    let ((land, moist_sum), temp_sum) = rayon::join(
        || h.iter().zip(&clim.moisture).filter(|(e, _)| **e > 0.0).fold((0usize, 0.0f64), |(land, sum), (_, &m)| (land + 1, sum + f64::from(m))),
        || clim.temperature_c.iter().fold(0.0f64, |sum, &t| sum + f64::from(t)),
    );

    WorldStats {
        cell_count: n,
        triangle_count: mesh.triangles.len(),
        avg_cell_km: mesh.avg_edge_rad * params.planet.radius_km,
        land_fraction: land as f32 / n.max(1) as f32,
        min_elevation_m: min_e,
        max_elevation_m: max_e,
        mean_temp_c: (temp_sum / n.max(1) as f64) as f32,
        mean_moisture: if land > 0 {
            (moist_sum / land as f64) as f32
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

    /// Cells of 10 km add to the world that cells of 60 km make, and change nothing else.
    #[test]
    fn a_fine_world_is_its_draft_in_more_detail() {
        let mut pipe = WorldPipeline::new();
        let mut params = WorldParams::default();
        params.mesh.subdivision = 8;
        let (draft, more) = pipe.draft(params.clone());
        assert!(more && draft.params.mesh.subdivision == 8 && draft.mesh.cell_count() == 163_842);

        // Someone wants another world: it stops, and what is complete serves again.
        let stopper = pipe.stopper.clone();
        pipe.ready = Some(Box::new(move |_| stopper.stop()));
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pipe.generate(params.clone())));
        assert!(made.err().is_some_and(|e| e.is::<crate::stop::Stopped>()));
        pipe.ready = None;
        pipe.stopper.reset();
        let fine = pipe.generate(params.clone());
        assert_eq!(fine.mesh.cell_count(), 5_898_242);
        assert!(fine.stats.stages.iter().filter(|s| s.cache_hit).count() >= 9);

        let n = draft.mesh.cell_count();
        let (a, b) = (&draft.elevation.elevation_m, &fine.elevation.elevation_m);
        let same = (0..n).filter(|&i| (a[i] > 0.0) == (b[i] > 0.0)).count() as f32 / n as f32;
        assert!(same > 0.975, "land & sea agree on {same} of the planet");
        let land = |w: &WorldSnapshot, f: &dyn Fn(usize) -> f32| {
            let (mut sum, mut area) = (0.0f64, 0.0f64);
            for i in (0..w.mesh.cell_count()).filter(|&i| w.elevation.elevation_m[i] > 0.0) {
                sum += f64::from(f(i) * w.mesh.areas[i]);
                area += f64::from(w.mesh.areas[i]);
            }
            (sum / area) as f32
        };
        let near = |what: &str, f: &dyn Fn(&WorldSnapshot) -> f32, gap: f32| {
            let (a, b) = (f(&draft), f(&fine));
            println!("{what}: {a} on wide cells, {b} on fine ones");
            assert!((a - b).abs() < gap, "{what}: {a} on wide cells, {b} on fine ones");
        };
        near("land", &|w| w.stats.land_fraction, 0.01);
        near("mean altitude", &|w| land(w, &|i| w.elevation.elevation_m[i]), 200.0);
        near("temperature", &|w| land(w, &|i| w.annual_climate.temperature_c[i]), 1.5);
        near("rain", &|w| land(w, &|i| world_core::state::precipitation_mm(w.annual_climate.moisture[i])), 40.0);
        near("trees", &|w| land(w, &|i| w.surface.cells[i].trees), 0.05);
        near("lakes", &|w| land(w, &|i| w.lakes.cover[i]), 0.03);
        let to_sea = |w: &WorldSnapshot| {
            let h = &w.elevation.elevation_m;
            let ends = (0..h.len()).filter(|&i| h[i] > 0.0 && h[w.rivers.receiver[i] as usize] <= 0.0);
            ends.map(|i| w.hydro.discharge_m3s[i]).sum::<f32>() / 1.0e6
        };
        near("water of rivers (10^6 m3/s)", &to_sea, 0.08);
        // Finer cells know higher summits, but not of another planet.
        let top = fine.stats.max_elevation_m / draft.stats.max_elevation_m;
        assert!((1.0..1.7).contains(&top), "{} m, then {} m", draft.stats.max_elevation_m, fine.stats.max_elevation_m);

        // What does not change the relief needs no draft.
        params.atmosphere.season_phase = 1.0;
        let (summer, more) = pipe.draft(params);
        assert!(!more && Arc::ptr_eq(&summer.rivers, &fine.rivers) && summer.stats.mean_temp_c != fine.stats.mean_temp_c);
    }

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
            assert!(elev[0] > 5480.0, "{name}: strong orogeny only reaches {:.0} m", elev[0]);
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
        let land_rain = |seed: &str, subdivision: u32| {
            let mut p = at(23.4, 0.0);
            p.seed = seed.to_string();
            p.mesh.subdivision = subdivision;
            let w = WorldPipeline::new().generate(p);
            let land: Vec<usize> = (0..w.mesh.cell_count()).filter(|&i| w.elevation.elevation_m[i] > 0.0).collect();
            let rain = |&i: &usize| world_core::state::precipitation_mm(w.annual_climate.moisture[i]);
            land.iter().map(rain).sum::<f32>() / land.len() as f32
        };
        // One world alone says little: from a seed to another, the gap goes from 15 to 28 %.
        let mean_rain = |subdivision: u32| {
            let seeds = ["terra-001", "beta", "gamma"];
            seeds.iter().map(|seed| land_rain(seed, subdivision)).sum::<f32>() / seeds.len() as f32
        };
        let (coarse, fine) = (mean_rain(5), mean_rain(7));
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
        assert!(soft < 0.98 * hard, "Rockfalls should soften cliffs: {soft} vs {hard}");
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
