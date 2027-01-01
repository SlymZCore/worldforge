use crate::erosion;
use crate::lakes::{balance_water, down_rivers, zeros, LakeMap};
use crate::mouths::Coast;
use crate::ponds::Ponds;
use crate::rivers::{self, RiverNetwork, Workings};
use rayon::prelude::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering::Relaxed};
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::state::precipitation_mm;
use world_core::{
    AtmoOceanState, ClimateState, ElevationState, ErosionTraces,
    Hand, HydroState, Landform, SphereMesh, TectonicState, WorldParams, WorldSeed, YearCycle,
};

/// Stage 7: local slope, upstream cell count, rivers & lakes along the drainage network of the eroded
/// relief, fed by the annual rain that falls on it. `hand` is what was changed by hand, with its share in the altitude
/// of each cell, and `former` the rivers of the same world before the last changes, with their workings.
#[allow(clippy::too_many_arguments)]
pub fn run_hydro(
    mesh: &SphereMesh,
    params: &WorldParams,
    tec: &TectonicState,
    elev: &ElevationState,
    annual_climate: &ClimateState,
    traces: &ErosionTraces,
    hand: Option<(&Hand, &[f32])>,
    former: Option<(&RiverNetwork, &Workings)>,
) -> (HydroState, RiverNetwork, LakeMap, Workings) {
    let n = mesh.cell_count();
    let cell_m = (mesh.avg_edge_rad * params.planet.radius_km * 1000.0).max(1.0);

    let slope: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let h = elev.elevation_m[i];
            let mut max_drop = 0.0f32;
            for &nb in mesh.neighbors_of(i) {
                let drop = h - elev.elevation_m[nb as usize];
                if drop > max_drop {
                    max_drop = drop;
                }
            }
            (max_drop / cell_m).clamp(0.0, 1.0)
        })
        .collect();

    let mut water = balance_water(mesh, &elev.elevation_m, annual_climate);
    crate::stop::check();
    let coast = match hand {
        Some((hand, lifts)) => Coast::by_hand(mesh, &elev.elevation_m, params, hand.clone(), lifts.to_vec()),
        None => Coast::new(mesh, &elev.elevation_m, params),
    }
    .settled(mesh);
    rivers::end_at_the_shore(mesh, &elev.elevation_m, &coast, traces, &mut water);
    let net = &water.drainage;
    let upstream: Vec<AtomicU32> = zeros(n);
    down_rivers(net, &net.land(), &zeros::<AtomicU8>(n), |i| {
        upstream[i].store(1 + net.donors(mesh, i).map(|d| upstream[d].load(Relaxed)).sum::<u32>(), Relaxed);
    });
    let flow_acc = upstream.into_par_iter().map(|cells| cells.into_inner() as f32).collect();

    let radius_m = params.planet.radius_km * 1000.0;
    let rugged: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let h = &elev.elevation_m;
            let uplift = tec.orogeny_lift_m[i] + 0.72 * tec.paleo_relief_m[i];
            coast.touch(mesh.positions[i]).rugged(|made_m| rivers::ruggedness(uplift, h[i], coast.drop_m(i).max(made_m)))
        })
        .collect();
    crate::stop::check();
    let beds = rivers::grade_beds(mesh, &elev.elevation_m, &rugged, &mut water, radius_m);
    let (mut rivers, workings) = RiverNetwork::build(mesh, coast, elev, &water, traces, annual_climate, &slope, &beds, &rugged, radius_m, former);
    if !rivers.coast.hand.is_empty() {
        // Where rain, or a river from elsewhere, makes up for what the sun takes back
        rivers.coast.ponds = Ponds::of(mesh, &rivers, |i| {
            let (rain_mm, temp_c) = (precipitation_mm(annual_climate.moisture[i]), annual_climate.temperature_c[i]);
            rain_mm > 0.5 * erosion::evaporation_capacity_mm(temp_c) || water.discharge[i].sqrt() > 0.004
        });
    }
    let discharge_m3s = (0..n).into_par_iter().map(|i| rivers.discharge_m3s(i, params.planet.radius_km)).collect();
    let landform = (0..n)
        .into_par_iter()
        .map(|i| {
            if elev.elevation_m[i] <= 0.0 {
                Landform::None
            } else if rivers.fjord[i] && rivers.strahler[i] > 0 {
                Landform::Fjord
            } else if rivers.has_delta(i) {
                Landform::Delta
            } else if water.lakes.salt[i] > 0.4 {
                Landform::SaltFlat
            } else if rivers.plain[i] > 0.35 {
                Landform::AlluvialPlain
            } else if traces.glacial[i] > 0.5 && slope[i] > 0.004 {
                Landform::GlacialValley
            } else {
                Landform::None
            }
        })
        .collect();
    (HydroState { slope, flow_acc, discharge_m3s, landform }, rivers, water.lakes, workings)
}

/// Equator & pole surface temperatures (°C, sea level) for a given axial tilt.
///
/// Annual insolation varies with latitude as `P2(cos tilt)`: more tilt gives the poles a larger
/// share of yearly sunlight, so the equator-pole contrast shrinks (and reverses above ~54°).
/// Half of that change is applied, as heat transport damps it; the global mean is preserved.
pub(crate) fn equator_pole_temps(axial_tilt_deg: f32) -> (f32, f32) {
    const EARTH_EQUATOR_C: f32 = 29.0;
    const EARTH_CONTRAST_C: f32 = 53.0;
    // Area-weighted mean over the sphere of the `lat_norm^1.55` temperature profile.
    const PROFILE_MEAN: f32 = 0.247;
    let p2 = |deg: f32| 1.5 * deg.to_radians().cos().powi(2) - 0.5;
    let contrast = EARTH_CONTRAST_C * lerp(1.0, p2(axial_tilt_deg) / p2(23.4), 0.5);
    let equator = EARTH_EQUATOR_C + PROFILE_MEAN * (contrast - EARTH_CONTRAST_C);
    (equator, equator - contrast)
}

/// Annual-mean temperature at sea level for a latitude, before any wind or current.
pub(crate) fn latitude_temperature(axial_tilt_deg: f32, lat_rad: f32) -> f32 {
    let (equator, pole) = equator_pole_temps(axial_tilt_deg);
    lerp(equator, pole, (lat_rad.abs() / std::f32::consts::FRAC_PI_2).min(1.0).powf(1.55))
}

/// Seasonal phases sampled over one orbit with their weights (8 evenly spaced dates; the
/// phase follows a sine, so intermediate dates occur twice). Weights sum to 1.
pub const ANNUAL_SAMPLES: [(f32, f32); 5] = [
    (-1.0, 0.125),
    (-std::f32::consts::FRAC_1_SQRT_2, 0.25),
    (0.0, 0.25),
    (std::f32::consts::FRAC_1_SQRT_2, 0.25),
    (1.0, 0.125),
];

/// Coarser sampling (4 dates), enough for the rain that feeds erosion.
pub const RAIN_SAMPLES: [(f32, f32); 3] = [(-1.0, 0.25), (0.0, 0.5), (1.0, 0.25)];

/// Course of the year at cell `i`, from climates sampled at the increasing phases of `dates`.
fn year_cycle(samples: &[(ClimateState, f32)], dates: &[(f32, f32)], i: usize) -> YearCycle {
    let at = |phase: f32, value: &dyn Fn(&ClimateState) -> f32| {
        let next = dates.iter().position(|d| d.0 >= phase).unwrap_or(dates.len() - 1).max(1);
        let (a, b) = (dates[next - 1].0, dates[next].0);
        let t = ((phase - a) / (b - a)).clamp(0.0, 1.0);
        lerp(value(&samples[next - 1].0), value(&samples[next].0), t)
    };
    let mut warmth_c = YearCycle::PHASES.map(|p| at(p, &|c| c.temperature_c[i]));
    let mut rain = YearCycle::PHASES.map(|p| at(p, &|c| precipitation_mm(c.moisture[i])));
    let mean = warmth_c.iter().sum::<f32>() / 6.0;
    warmth_c.iter_mut().for_each(|t| *t -= mean);
    let year = 2.0 * rain.iter().sum::<f32>();
    if year < 1e-3 {
        return YearCycle { warmth_c, ..YearCycle::EVEN };
    }
    rain.iter_mut().for_each(|r| *r /= year);
    YearCycle { warmth_c, rain }
}

/// Weighted mean of seasonal climates sampled at `dates` (increasing phases & weights, which must
/// sum to 1).
pub fn average_climates(samples: &[(ClimateState, f32)], dates: &[(f32, f32)]) -> ClimateState {
    let n = samples[0].0.temperature_c.len();
    let mean = |field: fn(&ClimateState) -> &[f32]| -> Vec<f32> {
        (0..n)
            .into_par_iter()
            .map(|i| samples.iter().map(|(c, w)| field(c)[i] * w).sum())
            .collect()
    };
    ClimateState {
        temperature_c: mean(|c| &c.temperature_c),
        moisture: mean(|c| &c.moisture),
        thermal_range_c: (0..n)
            .into_par_iter()
            .map(|i| {
                let temps = samples.iter().map(|(c, _)| c.temperature_c[i]);
                temps.clone().fold(f32::MIN, f32::max) - temps.fold(f32::MAX, f32::min)
            })
            .collect(),
        cycle: (0..n).into_par_iter().map(|i| year_cycle(samples, dates, i)).collect(),
    }
}

/// Stage 5 (Phase 2 coupled): physically grounded surface temperature (seasonal solar insolation,
/// axial tilt, continentality, altitude lapse rate, wind thermal advection) and precipitation
/// (wind-advected marine moisture, ITCZ convection, orographic windward rain & leeward rain shadows).
/// `seasons` are the phases & the air of those wanted, over the same relief.
pub fn run_climates<'a>(
    mesh: &SphereMesh,
    seed: WorldSeed,
    params: &WorldParams,
    elev: &ElevationState,
    seasons: impl Iterator<Item = (f32, &'a AtmoOceanState)>,
) -> Vec<ClimateState> {
    let n = mesh.cell_count();
    let clim_noise = Noise3D::new(seed.stage_u64("climate_var"));

    // Compute approximate distance to ocean (in hops) for continentality thermal swing.
    let mut coast_hops = vec![u16::MAX; n];
    let mut queue = VecDeque::new();
    for i in 0..n {
        if elev.elevation_m[i] <= 0.0 {
            coast_hops[i] = 0;
            if mesh.neighbors_of(i).iter().any(|&nb| elev.elevation_m[nb as usize] > 0.0) {
                queue.push_back(i);
            }
        }
    }
    while let Some(u) = queue.pop_front() {
        let d = coast_hops[u];
        if d > 40 {
            continue;
        }
        for &nb in mesh.neighbors_of(u) {
            let v = nb as usize;
            if coast_hops[v] == u16::MAX {
                coast_hops[v] = d + 1;
                queue.push_back(v);
            }
        }
    }

    let hop_km = mesh.avg_edge_rad * params.planet.radius_km;
    let tilt_factor = (params.planet.axial_tilt_deg / 23.4).min(2.2);
    let (equator_t, pole_t) = equator_pole_temps(params.planet.axial_tilt_deg);
    let temp_off = params.climate.temp_offset_c;
    let lapse = params.climate.lapse_rate_c_per_km;
    // The index grows slower than the rain it stands for: keep rainfall proportional to the setting.
    let moist_scale = params.climate.moisture_scale.powf(1.0 / 1.9);
    // The same at all seasons
    let noises: Vec<[f32; 2]> = mesh
        .positions
        .par_iter()
        .map(|&p| clim_noise.fbm_bands([(p, 3, 2.5, 2.0, 0.5), (p + Vec3::new(11.3, 4.7, 2.1), 4, 3.0, 2.0, 0.5)], f32::INFINITY))
        .collect();

    let climate = |(season, atmo): (f32, &AtmoOceanState)| {
        let declination_rad = (params.planet.axial_tilt_deg * season).to_radians();
        let (temperature_c, moisture): (Vec<f32>, Vec<f32>) = (0..n)
            .into_par_iter()
            .map(|i| {
                let [warmer, wetter] = noises[i];
                let lat = mesh.lats[i];
                let elev_km = (elev.elevation_m[i].max(0.0)) / 1000.0;
                let dist_km = (coast_hops[i].min(40) as f32) * hop_km;
                let continentality = (1.0 - (-dist_km / 1400.0).exp()).clamp(0.0, 1.0);

                // Seasonal solar zenith shift: oceans have high thermal inertia (smaller seasonal swing),
                // continental interiors swing dramatically between summer and winter.
                let thermal_inertia = if elev.elevation_m[i] <= 0.0 {
                    0.28
                } else {
                    0.48 + 0.52 * continentality
                };
                let eff_lat = (lat - declination_rad * thermal_inertia)
                    .abs()
                    .min(std::f32::consts::FRAC_PI_2);
                let lat_norm = eff_lat / std::f32::consts::FRAC_PI_2;

                let solar_t = lerp(equator_t, pole_t, lat_norm.powf(1.55));

                // Extra seasonal continental heating/cooling amplitude at mid/high latitudes
                let hemi_season = lat.signum() * season * tilt_factor;
                let cont_season_swing = if elev.elevation_m[i] > 0.0 {
                    hemi_season * continentality * smoothstep(10.0, 52.0, lat.abs().to_degrees()) * 11.5
                } else {
                    0.0
                };

                let is_sea = elev.elevation_m[i] <= 0.0;
                let regional_var = warmer * if is_sea { 0.8 } else { 2.6 };
                let ocean_mod = atmo.ocean_temp_anomaly_c[i] * if is_sea { 1.0 } else { 0.85 };
                let wind_t_mod = atmo.wind_temp_advection_c[i] * if elev.elevation_m[i] > 0.0 { 0.85 } else { 0.35 };

                // Under a sky without clouds, ground with no water to evaporate gets hotter than its latitude: the Sahara
                // is 4 to 5 degrees warmer than the parallel it lies on.
                let adv_m = atmo.advected_moisture[i];
                let clear_sky = if is_sea {
                    0.0
                } else {
                    (1.0 - smoothstep(0.12, 0.34, adv_m)) * (1.0 - smoothstep(28.0, 44.0, lat.abs().to_degrees()))
                };

                let temp = solar_t + 4.5 * clear_sky + cont_season_swing - elev_km * lapse + ocean_mod + wind_t_mod + regional_var + temp_off;

                // Phase 2 Moisture: directly driven by spherical wind advection, ITCZ convergence,
                // subtropical high-pressure subsidence, and orographic windward rain / leeward rain shadows!
                let moist_var = wetter * 0.11 * (adv_m / 0.35).min(1.0);

                // Cold seas already gave less vapor to the air: do not count the cold twice.
                let raw_m = (adv_m * 1.18 + moist_var).clamp(0.0, 1.15);
                let m = (raw_m * moist_scale).clamp(0.0, 1.0);

                (temp, m)
            })
            .unzip();

        ClimateState { temperature_c, moisture, thermal_range_c: vec![0.0; n], cycle: Vec::new() }
    };
    seasons.map(climate).collect()
}
