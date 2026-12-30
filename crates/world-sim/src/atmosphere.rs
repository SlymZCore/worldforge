use crate::ocean::{OceanState, FREEZING_C};
use rayon::prelude::*;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::{AtmoOceanState, ElevationState, SphereMesh, WindZone, WorldParams, WorldSeed};

/// Smooth a scalar field on the geodesic sphere by `iters` isotropic neighbor-averaging passes.
fn smooth_scalar(mesh: &SphereMesh, data: &[f32], iters: usize, alpha: f32) -> Vec<f32> {
    let mut cur = data.to_vec();
    let mut next = vec![0.0f32; cur.len()];
    for _ in 0..iters {
        next.par_iter_mut().enumerate().for_each(|(i, out)| {
            let nbs = mesh.neighbors_of(i);
            let mut sum = 0.0f32;
            for &nb in nbs {
                sum += cur[nb as usize];
            }
            let avg = sum / (nbs.len().max(1) as f32);
            *out = lerp(cur[i], avg, alpha);
        });
        std::mem::swap(&mut cur, &mut next);
    }
    cur
}

/// Smooth a tangent 3D vector field on the sphere and re-project onto each cell's tangent plane.
fn smooth_tangent_vec(mesh: &SphereMesh, data: &[Vec3], iters: usize, alpha: f32) -> Vec<Vec3> {
    let mut cur = data.to_vec();
    let mut next = vec![Vec3::ZERO; cur.len()];
    for _ in 0..iters {
        next.par_iter_mut().enumerate().for_each(|(i, out)| {
            let p = mesh.positions[i];
            let nbs = mesh.neighbors_of(i);
            let mut sum = Vec3::ZERO;
            for &nb in nbs {
                sum = sum + cur[nb as usize];
            }
            let avg = sum / (nbs.len().max(1) as f32);
            let blended = cur[i] * (1.0 - alpha) + avg * alpha;
            // Re-project onto tangent plane of cell i
            *out = blended - p * blended.dot(p);
        });
        std::mem::swap(&mut cur, &mut next);
    }
    cur
}

/// Compute local `(east, north)` gradient of a scalar field in `units / meter` on the sphere.
#[inline]
fn scalar_gradient_en(
    mesh: &SphereMesh,
    field: &[f32],
    i: usize,
    radius_m: f32,
) -> (f32, f32) {
    let p = mesh.positions[i];
    let (east, north) = p.tangent_basis();
    let f0 = field[i];

    // Weighted least-squares gradient in local tangent plane:
    // sum (df * dx) / sum (dx^2) works cleanly on quasi-regular hex/pent geodesic cells.
    let mut s_xx = 0.0f32;
    let mut s_yy = 0.0f32;
    let mut s_xy = 0.0f32;
    let mut s_xf = 0.0f32;
    let mut s_yf = 0.0f32;

    for &nb in mesh.neighbors_of(i) {
        let j = nb as usize;
        let dp = mesh.positions[j] - p;
        let dx = dp.dot(east) * radius_m;
        let dy = dp.dot(north) * radius_m;
        let df = field[j] - f0;
        s_xx += dx * dx;
        s_yy += dy * dy;
        s_xy += dx * dy;
        s_xf += dx * df;
        s_yf += dy * df;
    }

    let det = s_xx * s_yy - s_xy * s_xy;
    if det.abs() < 1e-6 {
        return (0.0, 0.0);
    }
    let inv_det = 1.0 / det;
    let gx = (s_yy * s_xf - s_xy * s_yf) * inv_det;
    let gy = (s_xx * s_yf - s_xy * s_xf) * inv_det;
    (gx, gy)
}

/// Stage 4 (Phase 2): Physically grounded planetary atmospheric circulation solver.
///
/// Computes:
/// 1. Rotation- & season-dependent Hadley / Ferrel / Polar cellular sea-level pressure (MSLP in hPa)
///    coupled with land-sea thermal pressure anomalies (monsoons & continental highs/lows).
/// 2. Analytical Geostrophic + Ekman surface friction balance (`PGF + Coriolis + Drag = 0`)
///    yielding realistic trade winds, westerlies, polar easterlies, cyclonic lows & anticyclonic highs.
/// 3. Orographic barrier deflection, windward adiabatic uplift & leeward Foehn / rain shadow forcing.
/// 4. Iterative upwind spherical advection of marine moisture & thermal anomalies along the 3D wind field,
///    fed by the temperature of the sea surface (warm & cold currents, upwelling).
pub fn run_atmosphere_phase2(
    mesh: &SphereMesh,
    seed: WorldSeed,
    params: &WorldParams,
    elev: &ElevationState,
    ocean: &OceanState,
) -> AtmoOceanState {
    run_air_masses(mesh, params, elev, run_winds(mesh, seed, params, elev), ocean)
}

/// Pressure & surface winds of one season. They do not depend on the ocean, which they drive.
pub struct Winds {
    pub wind_vec: Vec<Vec3>,
    wind_speed_ms: Vec<f32>,
    pressure_hpa: Vec<f32>,
    wind_zone: Vec<WindZone>,
    itcz_weight: Vec<f32>,
    orographic_precip: Vec<f32>,
}

/// Scale smoothing & advection hops with mesh subdivision so physical scales (~600-1200 km)
/// stay consistent from Level 4 (2.5k) to Level 7 (164k).
fn subdivision_scale(mesh: &SphereMesh) -> usize {
    match mesh.subdivision {
        0..=4 => 1usize,
        5 => 2,
        6 => 3,
        _ => 5,
    }
}

pub fn run_winds(
    mesh: &SphereMesh,
    seed: WorldSeed,
    params: &WorldParams,
    elev: &ElevationState,
) -> Winds {
    let n = mesh.cell_count();
    let radius_m = params.planet.radius_km * 1000.0;
    let atmo_noise = Noise3D::new(seed.stage_u64("atmosphere_rossby"));

    let subdiv_scale = subdivision_scale(mesh);

    // 1. Synoptic land-fraction mask (smoothed continentality for thermal highs/lows)
    let land_raw: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| if elev.elevation_m[i] > 0.0 { 1.0 } else { 0.0 })
        .collect();
    let land_smooth = smooth_scalar(mesh, &land_raw, 4 * subdiv_scale, 0.72);

    // Smoothed elevation for synoptic orographic gradients (avoids cell-scale jaggedness)
    let elev_pos: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| elev.elevation_m[i].max(0.0))
        .collect();
    let elev_smooth = smooth_scalar(mesh, &elev_pos, subdiv_scale, 0.55);

    // 2. Planetary rotation & seasonal solar declination
    let rot_hours = params.planet.rotation_hours;
    let omega = (2.0 * std::f32::consts::PI) / (rot_hours * 3600.0);
    // Rossby-inspired cell count per hemisphere:
    // 24h -> 3.0 cells (Hadley, Ferrel, Polar)
    // 96h -> ~1.6 cells (expanded Hadley)
    // 8h  -> ~4.9 cells (multi-band fast rotator)
    let rot_ratio = (24.0 / rot_hours).clamp(0.18, 4.0);
    let n_cells = (3.0 * rot_ratio.powf(0.45)).clamp(1.2, 5.2);

    let tilt_rad = params.planet.axial_tilt_deg.to_radians();
    let season = params.atmosphere.season_phase; // -1..+1
    let declination = tilt_rad * season;
    // Seasonal forcing relative to Earth: exactly 0 without axial tilt (no tilt, no seasons).
    let seasonality = season * (params.planet.axial_tilt_deg / 23.4).min(2.0);
    let p_contrast = params.atmosphere.pressure_contrast;

    // 3. Mean Sea-Level Pressure (hPa) & ITCZ weight
    let (raw_pressure, itcz_weight): (Vec<f32>, Vec<f32>) = (0..n)
        .into_par_iter()
        .map(|i| {
            let p = mesh.positions[i];
            let lat = mesh.lats[i];
            let ls = land_smooth[i];

            // ITCZ shifts toward summer hemisphere, further over low-inertia continents
            let itcz_lat = declination * (0.42 + 0.36 * ls);
            let phi_eff = (lat - itcz_lat).clamp(
                -std::f32::consts::FRAC_PI_2,
                std::f32::consts::FRAC_PI_2,
            );
            let abs_eff = phi_eff.abs();
            let u = (abs_eff / std::f32::consts::FRAC_PI_2).clamp(0.0, 1.0);

            // Zonal cellular pressure wave:
            // u=0 (ITCZ): -1 -> Low
            // u=1/n_cells (Subtropical High): +1 -> High
            // u=2/n_cells (Subpolar Low): -1 -> Deep Low
            // u=1 (Pole): High (for odd n_cells)
            let phase = u * n_cells * std::f32::consts::PI;
            let wave = -phase.cos();

            // Envelope: deeper subpolar lows & strong subtropical highs, gentle equatorial trough
            let amp = if wave >= 0.0 {
                lerp(9.5, 6.0, u)
            } else {
                lerp(6.5, 14.0, smoothstep(0.15, 0.75, u))
            };
            let zonal_dp = wave * amp;

            // Land-sea thermal pressure anomalies (Monsoons & Continental Highs/Lows)
            let lat_deg = lat.abs().to_degrees();
            let monsoon_band = smoothstep(5.0, 22.0, lat_deg) * (1.0 - smoothstep(48.0, 74.0, lat_deg));
            let polar_cont_band = smoothstep(28.0, 58.0, lat_deg);

            // Hemisphere seasonal thermal forcing: positive in summer hemisphere, negative in winter
            let hemi_season = lat.signum() * seasonality;
            let thermal_dp = if hemi_season >= 0.0 {
                // Summer: continental thermal low (draws monsoon inward) + stronger oceanic subtropical high
                let cont_low = -12.5 * ls * hemi_season * monsoon_band;
                let ocean_high = 4.5 * (1.0 - ls) * hemi_season * monsoon_band;
                cont_low + ocean_high
            } else {
                // Winter: Siberian-like continental high + deeper oceanic subpolar storm low
                let winter = -hemi_season;
                let cont_high = 14.0 * ls * winter * polar_cont_band;
                let ocean_low = -6.5 * (1.0 - ls) * winter * polar_cont_band;
                cont_high + ocean_low
            };

            // Annual-mean continentality baseline (even at equinox, tropical land is slightly warmer,
            // high-lat continents slightly cooler, and subtropical oceans host semi-permanent highs)
            let subtrop_belt = (-((lat_deg - 30.0) / 14.0).powi(2)).exp();
            let annual_ls_dp = -3.2 * ls * (-((lat_deg - 16.0) / 16.0).powi(2)).exp()
                + 3.0 * ls * smoothstep(42.0, 72.0, lat_deg)
                + 3.6 * (1.0 - ls) * subtrop_belt;

            // Planetary Rossby wave perturbations (semi-permanent highs & lows)
            let rossby = atmo_noise.fbm(p, 3, 2.4, 2.0, 0.5) * 4.2;

            let mslp = 1013.25 + (zonal_dp + thermal_dp + annual_ls_dp + rossby) * p_contrast;

            // ITCZ convective uplift weight peaks along the thermal equator
            let itcz_width = (13.0 / (n_cells / 3.0).sqrt()).clamp(7.0, 22.0);
            let itcz = (-((abs_eff.to_degrees()) / itcz_width).powi(2)).exp();

            (mslp.clamp(965.0, 1055.0), itcz)
        })
        .unzip();

    // Smooth MSLP to synoptic scale so geostrophic derivatives are clean and artifact-free
    let pressure_hpa = smooth_scalar(mesh, &raw_pressure, 3 * subdiv_scale, 0.65);

    // 4. Geostrophic + Ekman Friction Surface Wind Solver + Orographic Deflection
    let oro_strength = params.atmosphere.orographic_strength;
    let rho_air = 1.225f32;

    let (raw_wind, orographic_precip): (Vec<Vec3>, Vec<f32>) = (0..n)
        .into_par_iter()
        .map(|i| {
            let p = mesh.positions[i];
            let lat = mesh.lats[i];
            let (east, north) = p.tangent_basis();

            // Pressure gradient in Pa / m (1 hPa = 100 Pa)
            let (dp_e_hpa, dp_n_hpa) = scalar_gradient_en(mesh, &pressure_hpa, i, radius_m);
            let gx = dp_e_hpa * 100.0;
            let gy = dp_n_hpa * 100.0;

            let f = 2.0 * omega * lat.sin();
            let h = elev.elevation_m[i];
            let is_land = h > 0.0;

            // Surface Ekman/Rayleigh drag: lower over ocean, higher over continents & high mountains
            let h_rough = if is_land {
                (h / 4500.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            // Scale friction gently with omega so slow rotators don't produce extreme speeds
            let omega_ref = (omega / 7.292e-5).clamp(0.35, 3.0);
            let kappa = if is_land {
                (6.0e-5 + 4.5e-5 * h_rough) * (0.65 + 0.35 * omega_ref)
            } else {
                2.8e-5 * (0.65 + 0.35 * omega_ref)
            };

            let denom = rho_air * (f * f + kappa * kappa).max(1e-11);
            let mut vx = (-kappa * gx - f * gy) / denom;
            let mut vy = (f * gx - kappa * gy) / denom;

            // Soft physical speed cap (realistic surface winds ~0..26 m/s)
            let raw_spd = (vx * vx + vy * vy).sqrt();
            if raw_spd > 1e-4 {
                let capped = 26.0 * (raw_spd / 22.0).tanh();
                let scale = capped / raw_spd;
                vx *= scale;
                vy *= scale;
            }

            // Orographic barrier interaction (elevation gradient in m/m)
            let (dh_e, dh_n) = scalar_gradient_en(mesh, &elev_smooth, i, radius_m);
            let slope_mag = (dh_e * dh_e + dh_n * dh_n).sqrt();
            let mut oro = 0.0f32;

            if is_land && slope_mag > 1e-5 {
                // Vertical velocity proxy w_oro = v · ∇h (m/s of forced ascent/descent)
                let w_oro = vx * dh_e + vy * dh_n;
                let elev_weight = smoothstep(150.0, 1800.0, h);
                oro = ((w_oro * 32.0) * (0.35 + 0.65 * elev_weight) * oro_strength)
                    .tanh()
                    .clamp(-1.0, 1.0);

                // Deflect wind around high mountain barriers when blowing uphill
                if w_oro > 0.0 && h > 500.0 && oro_strength > 0.01 {
                    let nx = dh_e / slope_mag;
                    let ny = dh_n / slope_mag;
                    let v_normal = vx * nx + vy * ny;
                    let block = (smoothstep(500.0, 3400.0, h) * 0.55 * oro_strength).clamp(0.0, 0.72);
                    vx -= nx * v_normal * block;
                    vy -= ny * v_normal * block;
                }
            }

            let w_vec = east * vx + north * vy;
            (w_vec, oro)
        })
        .unzip();

    // Lightly smooth surface winds for coherent streamlines
    let wind_vec = smooth_tangent_vec(mesh, &raw_wind, subdiv_scale.min(2), 0.45);
    let wind_speed_ms: Vec<f32> = wind_vec.par_iter().map(|v| v.length()).collect();

    // 5. Classify dominant circulation zone for each cell
    let wind_zone: Vec<WindZone> = (0..n)
        .into_par_iter()
        .map(|i| {
            let lat = mesh.lats[i];
            let ls = land_smooth[i];
            let itcz = itcz_weight[i];
            let pres = pressure_hpa[i];
            let (east, _north) = mesh.positions[i].tangent_basis();
            let u_east = wind_vec[i].dot(east);
            let spd = wind_speed_ms[i];

            let abs_lat_deg = lat.abs().to_degrees();
            let hemi_season = lat.signum() * seasonality;

            if itcz > 0.62 && spd < 6.5 {
                WindZone::ItczDoldrums
            } else if hemi_season.abs() > 0.35
                && ls > 0.25
                && ls < 0.92
                && abs_lat_deg > 7.0
                && abs_lat_deg < 42.0
                && spd > 5.0
            {
                WindZone::Monsoon
            } else if pres > 1020.5 && abs_lat_deg > 16.0 && abs_lat_deg < 45.0 && spd < 5.5 {
                WindZone::SubtropicalHigh
            } else if u_east > 1.2 {
                WindZone::Westerlies
            } else if pres < 1003.5 && abs_lat_deg > 42.0 {
                WindZone::PolarFront
            } else if abs_lat_deg > 58.0 {
                WindZone::PolarEasterlies
            } else if itcz > 0.52 {
                WindZone::ItczDoldrums
            } else {
                WindZone::TradeWinds
            }
        })
        .collect();

    Winds { wind_vec, wind_speed_ms, pressure_hpa, wind_zone, itcz_weight, orographic_precip }
}

/// Speed at which the wind of each neighbor blows towards a cell, in the order of `neighbors_of`. It stays the
/// same while the wind carries heat & water over dozens of steps.
type Inflow = [f32; 6];

fn inflow(mesh: &SphereMesh, wind_vec: &[Vec3]) -> Vec<Inflow> {
    (0..mesh.cell_count())
        .into_par_iter()
        .map(|i| {
            let mut out = Inflow::default();
            for (blow, &nb) in out.iter_mut().zip(mesh.neighbors_of(i)) {
                let to_i = mesh.positions[i] - mesh.positions[nb as usize];
                *blow = wind_vec[nb as usize].dot(to_i) / to_i.length().max(1e-6);
            }
            out
        })
        .collect()
}

/// Sum of the winds stronger than `least` that blow towards a cell, and of what they carry.
#[inline]
fn gather(neighbors: &[u32], blows: &Inflow, least: f32, carried: &[f32]) -> (f32, f32) {
    let (mut w_sum, mut sum) = (0.0f32, 0.0f32);
    for (&nb, &blow) in neighbors.iter().zip(blows) {
        if blow > least {
            w_sum += blow;
            sum += blow * carried[nb as usize];
        }
    }
    (w_sum, sum)
}

/// Carries the heat anomaly of the sea inland along the wind, fading over ~900 km.
fn carry_sea_heat(
    mesh: &SphereMesh,
    params: &WorldParams,
    elev: &ElevationState,
    inflow: &[Inflow],
    ocean: &OceanState,
) -> Vec<f32> {
    let keep = (-mesh.avg_edge_rad * params.planet.radius_km / 900.0).exp();
    let mut air = ocean.heat_anomaly_c.clone();
    let mut next = air.clone();
    for _ in 0..(9 * subdivision_scale(mesh)) {
        next.par_iter_mut().enumerate().for_each(|(i, out)| {
            if elev.elevation_m[i] <= 0.0 {
                return;
            }
            let nbs = mesh.neighbors_of(i);
            let mut around = 0.0f32;
            for &nb in nbs {
                around += air[nb as usize];
            }
            let (w_sum, upwind) = gather(nbs, &inflow[i], 0.0, &air);
            around /= nbs.len().max(1) as f32;
            // Sea breezes mix the coast even when the main wind blows offshore.
            let main_wind = if w_sum > 0.2 { upwind / w_sum } else { around };
            *out = lerp(around, main_wind, 0.65) * keep;
        });
        std::mem::swap(&mut air, &mut next);
    }
    air
}

/// Humidity that soils & plants keep up far from any sea, compared with the air over a sea of the same
/// warmth. About 40 % of the rain of continents comes from their own evaporation (van der Ent 2010).
const SOIL_VAPOR: f32 = 0.36;

/// Rough temperature of the water that feeds the air, `lat_norm` going from 0 at the equator to 1
/// at the poles. Sea water never gets colder than its freezing point.
#[inline]
fn evaporating_sea_c(lat_norm: f32, heat_anomaly_c: f32) -> f32 {
    (lerp(29.0, -20.0, lat_norm.powf(1.5)) + heat_anomaly_c).max(FREEZING_C)
}

/// Moisture & heat carried by the winds of `winds` over the sea surface of `ocean`.
fn run_air_masses(
    mesh: &SphereMesh,
    params: &WorldParams,
    elev: &ElevationState,
    winds: Winds,
    ocean: &OceanState,
) -> AtmoOceanState {
    let Winds { wind_vec, wind_speed_ms, pressure_hpa, wind_zone, itcz_weight, orographic_precip } = winds;
    let n = mesh.cell_count();
    let subdiv_scale = subdivision_scale(mesh);
    let inflow = inflow(mesh, &wind_vec);
    let sea_heat = carry_sea_heat(mesh, params, elev, &inflow, ocean);
    // Air chilled from below by cold water is stable: clouds stay low and hardly rain, which
    // makes fog and hyper-arid coasts (Atacama, Namib). Only matters where the sun is strong.
    let cold_coast: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let lat_deg = mesh.lats[i].abs().to_degrees();
            smoothstep(2.0, 5.5, -sea_heat[i]) * (1.0 - smoothstep(36.0, 52.0, lat_deg))
        })
        .collect();

    // 6. Iterative Upwind Spherical Advection of Atmospheric Moisture & Thermal Anomalies
    // Compute baseline sea-surface evaporation potential (Clausius-Clapeyron proxy)
    let mut vapor: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let lat_norm = (mesh.lats[i].abs() / std::f32::consts::FRAC_PI_2).clamp(0.0, 1.0);
            let sst_approx = evaporating_sea_c(lat_norm, sea_heat[i]);
            let evap = smoothstep(-14.0, 26.0, sst_approx) * 0.82 + 0.16;
            if elev.elevation_m[i] <= 0.0 {
                evap
            } else {
                evap * SOIL_VAPOR
            }
        })
        .collect();
    let mut next_vapor = vec![0.0f32; n];
    let mut precip_accum = vec![0.0f32; n];

    let transport = params.atmosphere.moisture_transport;
    // Losses are expressed per km of travel, so that rain reaches as far inland on every mesh.
    let step_km = mesh.avg_edge_rad * params.planet.radius_km;
    // Earth-sized distances, so that small & large planets share the same climate belts.
    let step_ref_km = mesh.avg_edge_rad * 6371.0;
    let advect_iters = ((4200.0 / step_ref_km) as usize).clamp(18, 70);
    // Humidity fades over ~3000 km of flat land, towards what forests & soils give back.
    let base_loss = 1.0 / (3000.0 * transport);
    // Rain belt where polar and subtropical air masses meet (~50 deg with three cells).
    let rotation = (24.0 / params.planet.rotation_hours).clamp(0.18, 4.0);
    let front_lat = (150.0 / (3.0 * rotation.powf(0.45)).clamp(1.2, 5.2)).min(62.0);

    // All that does not change from one step to the next
    enum Air {
        /// Humidity the sea recharges the air to, and the share that rains.
        Sea { supply: f32, rain_rate: f32 },
        /// Share that rains, the share that goes on, and what soils & plants add to it.
        Land { rain_rate: f32, keep: f32, soil: f32 },
    }
    let airs: Vec<Air> = (0..n)
            .into_par_iter()
            .map(|i| {
                let h = elev.elevation_m[i];
                let pres = pressure_hpa[i];
                let itcz = itcz_weight[i];
                let oro = orographic_precip[i];

                // Low pressure (cyclonic uplift) enhances precipitation; high pressure (subsidence) suppresses it
                let low_uplift = smoothstep(1015.0, 996.0, pres);
                let high_suppress = smoothstep(1016.0, 1030.0, pres);

                let lat_norm = (mesh.lats[i].abs() / std::f32::consts::FRAC_PI_2).clamp(0.0, 1.0);
                let sst_approx = evaporating_sea_c(lat_norm, sea_heat[i]);
                let evap_cap = smoothstep(-14.0, 26.0, sst_approx) * 0.84 + 0.14;

                let warm_sea = smoothstep(0.8, 5.0, sea_heat[i]);
                // Storms are born along the front, then drift & die towards the pole: rain fades
                // slowly on that side, and falls more easily there.
                let past_front = mesh.lats[i].abs().to_degrees() - front_lat;
                let front = (-(past_front / if past_front > 0.0 { 35.0 } else { 15.0 }).powi(2)).exp();
                let storms = front * (0.34 + 0.80 * smoothstep(-5.0, 10.0, past_front));

                if h <= 0.0 {
                    let rain_rate = ((0.32 + 0.55 * itcz + 0.36 * low_uplift - 0.34 * high_suppress
                        + 0.16 * warm_sea)
                        * (1.0 - 0.75 * cold_coast[i]))
                        .clamp(0.03, 1.15);
                    Air::Sea { supply: evap_cap + 0.12 * warm_sea, rain_rate }
                } else {
                    // Land: windward orographic uplift triggers heavy rain & depletes downwind vapor!
                    let oro_rain = oro.max(0.0) * 0.85;
                    let lee_dry = (-oro).max(0.0) * 0.45;
                    let height_loss = smoothstep(1200.0, 4800.0, h) * 0.0009;

                    let rain_rate = ((0.46
                        + 0.82 * itcz
                        + 0.40 * low_uplift
                        + storms
                        + oro_rain
                        - 0.34 * high_suppress
                        - lee_dry
                        + 0.16 * warm_sea)
                        * (1.0 - 0.85 * cold_coast[i]))
                        .clamp(0.02, 1.35);

                    // Deplete vapor passing over windward mountains & dry interiors
                    let loss = base_loss + oro_rain * 0.0035 + height_loss;
                    let soil = SOIL_VAPOR * evap_cap * (1.0 - (-base_loss * step_km).exp());
                    Air::Land { rain_rate, keep: (-loss * step_km).exp(), soil }
                }
            })
            .collect();

    for iter in 0..advect_iters {
        let accumulate_precip = iter >= advect_iters / 2;
        next_vapor.par_iter_mut().zip(&mut precip_accum).enumerate().for_each(|(i, (next, precip))| {
            let nbs = mesh.neighbors_of(i);
            // Upwind gathering: neighbors whose wind blows toward cell i
            let (w_sum, q_upwind) = gather(nbs, &inflow[i], 0.15, &vapor);
            let q_in = if w_sum > 1e-4 {
                lerp(vapor[i], q_upwind / w_sum, 0.78)
            } else {
                // Calm zone (ITCZ doldrums / high pressure center): gentle isotropic mixing
                let mut avg = 0.0f32;
                for &nb in nbs {
                    avg += vapor[nb as usize];
                }
                lerp(vapor[i], avg / (nbs.len().max(1) as f32), 0.35)
            };
            let rain;
            (*next, rain) = match airs[i] {
                // Ocean: recharge atmospheric humidity toward sea-surface evaporation equilibrium
                Air::Sea { supply, rain_rate } => {
                    let q_next = lerp(q_in, supply, 0.42);
                    (q_next, (q_next * rain_rate).clamp(0.0, 1.0))
                }
                Air::Land { rain_rate, keep, soil } => ((q_in * keep + soil).clamp(0.02, 1.0), (q_in * rain_rate).clamp(0.0, 1.0)),
            };
            if accumulate_precip {
                *precip += rain;
            }
        });
        std::mem::swap(&mut vapor, &mut next_vapor);
    }

    let accum_count = (advect_iters - advect_iters / 2).max(1) as f32;
    let advected_raw: Vec<f32> = precip_accum
        .par_iter()
        .map(|&s| (s / accum_count).clamp(0.0, 1.0))
        .collect();
    let advected_moisture = smooth_scalar(mesh, &advected_raw, subdiv_scale.min(2), 0.45);

    // 7. Wind-driven Thermal Advection (warm/cold air masses blowing from oceans or latitudes)
    let mut t_adv: Vec<f32> = vec![0.0; n];
    let mut next_t_adv: Vec<f32> = vec![0.0; n];
    let t_iters = (6 * subdiv_scale).clamp(8, 22);
    let local_heat: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let p = mesh.positions[i];
            let (_east, north) = p.tangent_basis();
            // Meridional wind brings warmer air poleward or colder air equatorward
            let v_north = wind_vec[i].dot(north);
            let poleward = v_north * mesh.lats[i].signum();
            // Poleward flow (positive) warms; equatorward flow (negative) cools
            let local_merid = (poleward / 14.0).clamp(-1.0, 1.0) * 4.2;
            // Foehn warming on leeward mountain slopes
            let foehn = (-orographic_precip[i]).max(0.0) * 2.8;
            local_merid + foehn
        })
        .collect();
    for _ in 0..t_iters {
        next_t_adv.par_iter_mut().enumerate().for_each(|(i, out)| {
            let (w_sum, t_up) = gather(mesh.neighbors_of(i), &inflow[i], 0.2, &t_adv);
            let carried = if w_sum > 1e-4 { t_up / w_sum } else { t_adv[i] };
            *out = lerp(carried, local_heat[i], 0.28).clamp(-8.0, 8.0);
        });
        std::mem::swap(&mut t_adv, &mut next_t_adv);
    }
    let wind_temp_advection_c = smooth_scalar(mesh, &t_adv, subdiv_scale.min(2), 0.5);

    // 8. Fog: moist air over cold water, blown onto low coasts
    let coastal_fog = (0..n)
        .into_par_iter()
        .map(|i| cold_coast[i] * (1.0 - smoothstep(500.0, 1100.0, elev.elevation_m[i])))
        .collect();

    AtmoOceanState {
        wind_vec,
        wind_speed_ms,
        pressure_hpa,
        wind_zone,
        itcz_weight,
        orographic_precip,
        advected_moisture,
        wind_temp_advection_c,
        ocean_temp_anomaly_c: sea_heat,
        coastal_fog,
    }
}
