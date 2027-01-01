use crate::ocean::{OceanState, FREEZING_C};
use crate::sweeps::sweep;
use rayon::prelude::*;
use std::array::from_fn;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::{AtmoOceanState, ElevationState, SphereMesh, WindZone, WorldParams, WorldSeed};

// Several seasons are worked out side by side, `K` of them: each cell waits for its neighbors once for all.

/// Smooth scalar fields on the geodesic sphere by `iters` isotropic neighbor-averaging passes.
fn smooth_scalar<const K: usize>(mesh: &SphereMesh, fields: Vec<[f32; K]>, iters: usize, alpha: f32) -> Vec<[f32; K]> {
    sweep(mesh, fields, iters, |_, own, around, last| {
        let sum = total(around, last);
        from_fn(|k| {
            let avg = sum[k] / (5.0 + last);
            lerp(own[k], avg, alpha)
        })
    })
}

/// Sum over the neighbors, see `sweep`.
#[inline(always)]
fn total<const K: usize>([a, b, c, d, e, f]: [&[f32; K]; 6], last: f32) -> [f32; K] {
    from_fn(|k| 0.0 + a[k] + b[k] + c[k] + d[k] + e[k] + f[k] * last)
}

/// Tangent vectors of each season: their x, y & z.
type Flows<const K: usize> = [[f32; K]; 3];

#[inline]
fn flow<const K: usize>(flows: &Flows<K>, s: usize) -> Vec3 {
    Vec3::new(flows[0][s], flows[1][s], flows[2][s])
}

/// Smooth tangent 3D vector fields on the sphere and re-project onto each cell's tangent plane.
fn smooth_tangent_vec<const K: usize>(mesh: &SphereMesh, fields: Vec<Flows<K>>, iters: usize, alpha: f32) -> Vec<Flows<K>> {
    sweep(mesh, fields, iters, |i, own, around, last| {
        let p = mesh.positions[i];
        let share = 1.0 / (5.0 + last);
        let blended: Flows<K> = from_fn(|d| {
            let sum = total(around.map(|flows| &flows[d]), last);
            from_fn(|s| own[d][s] * (1.0 - alpha) + sum[s] * share * alpha)
        });
        // Re-project onto tangent plane of cell i
        let up: [f32; K] = from_fn(|s| blended[0][s] * p.x + blended[1][s] * p.y + blended[2][s] * p.z);
        from_fn(|d| from_fn(|s| blended[d][s] - [p.x, p.y, p.z][d] * up[s]))
    })
}

/// Local `(east, north)` gradients of scalar fields in `units / meter` on the sphere.
#[inline]
fn gradients_en<const K: usize>(mesh: &SphereMesh, field: impl Fn(usize) -> [f32; K], i: usize, radius_m: f32) -> [(f32, f32); K] {
    let p = mesh.positions[i];
    let (east, north) = p.tangent_basis();
    let f0 = field(i);

    // Weighted least-squares gradient in local tangent plane:
    // sum (df * dx) / sum (dx^2) works cleanly on quasi-regular hex/pent geodesic cells.
    let mut s_xx = 0.0f32;
    let mut s_yy = 0.0f32;
    let mut s_xy = 0.0f32;
    let mut s_xf = [0.0f32; K];
    let mut s_yf = [0.0f32; K];

    for &nb in mesh.neighbors_of(i) {
        let j = nb as usize;
        let dp = mesh.positions[j] - p;
        let dx = dp.dot(east) * radius_m;
        let dy = dp.dot(north) * radius_m;
        let f = field(j);
        s_xx += dx * dx;
        s_yy += dy * dy;
        s_xy += dx * dy;
        for k in 0..K {
            let df = f[k] - f0[k];
            s_xf[k] += dx * df;
            s_yf[k] += dy * df;
        }
    }

    let det = s_xx * s_yy - s_xy * s_xy;
    if det.abs() < 1e-6 {
        return [(0.0, 0.0); K];
    }
    let inv_det = 1.0 / det;
    from_fn(|k| {
        let gx = (s_yy * s_xf[k] - s_xy * s_yf[k]) * inv_det;
        let gy = (s_xx * s_yf[k] - s_xy * s_xf[k]) * inv_det;
        (gx, gy)
    })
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
///
/// Gives the air of each season of `phases` (see `AtmosphereParams::season_phase`, which is not read). `winds` are those of
/// `run_winds` for the first ones, if known.
pub fn run_atmosphere_phase2(
    mesh: &SphereMesh,
    seed: WorldSeed,
    params: &WorldParams,
    elev: &ElevationState,
    ocean: &OceanState,
    phases: &[f32],
    mut winds: Option<Winds<4>>,
) -> Vec<AtmoOceanState> {
    let mut airs = Vec::with_capacity(phases.len() + 3);
    for phases in phases.chunks(4) {
        // As many seasons as processors handle at once: one more, for a place left, costs next to nothing.
        let four = from_fn(|k| phases.get(k).copied().unwrap_or(0.0));
        let winds = winds.take().unwrap_or_else(|| run_winds(mesh, seed, params, elev, four));
        airs.extend(run_air_masses(mesh, params, elev, winds, ocean));
    }
    airs.truncate(phases.len());
    airs
}

/// Pressure & surface winds of a few seasons. They do not depend on the ocean, which they drive.
pub struct Winds<const K: usize> {
    wind_vec: Vec<Flows<K>>,
    wind_speed_ms: Vec<[f32; K]>,
    pressure_hpa: Vec<[f32; K]>,
    wind_zone: Vec<[WindZone; K]>,
    itcz_weight: Vec<[f32; K]>,
    /// Where the air that rose along the thermal equator sinks back, dry & warm, in `[0, 1]`.
    sinking: Vec<[f32; K]>,
    orographic_precip: Vec<[f32; K]>,
}

impl<const K: usize> Winds<K> {
    /// Mean in each cell, from the weight of each of the first seasons.
    pub fn mean(&self, weights: &[f32]) -> Vec<Vec3> {
        let mean = |flows: &Flows<K>| weights.iter().enumerate().fold(Vec3::ZERO, |mean, (s, &weight)| mean + flow(flows, s) * weight);
        self.wind_vec.par_iter().map(mean).collect()
    }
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

pub fn run_winds<const K: usize>(mesh: &SphereMesh, seed: WorldSeed, params: &WorldParams, elev: &ElevationState, phases: [f32; K]) -> Winds<K> {
    let n = mesh.cell_count();
    let radius_m = params.planet.radius_km * 1000.0;
    let atmo_noise = Noise3D::new(seed.stage_u64("atmosphere_rossby"));
    let subdiv_scale = subdivision_scale(mesh);

    // 1. Synoptic land-fraction mask (smoothed continentality for thermal highs/lows)
    let land_raw: Vec<[f32; 1]> = (0..mesh.cell_count())
        .into_par_iter()
        .map(|i| [if elev.elevation_m[i] > 0.0 { 1.0 } else { 0.0 }])
        .collect();
    let land_smooth = smooth_scalar(mesh, land_raw, 4 * subdiv_scale, 0.72);

    // Smoothed elevation for synoptic orographic gradients (avoids cell-scale jaggedness)
    let elev_pos: Vec<[f32; 1]> = elev.elevation_m.par_iter().map(|h| [h.max(0.0)]).collect();
    let elev_smooth = smooth_scalar(mesh, elev_pos, subdiv_scale, 0.55);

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
    // Seasonal forcing relative to Earth: exactly 0 without axial tilt (no tilt, no seasons).
    let seasonality = |season: f32| season * (params.planet.axial_tilt_deg / 23.4).min(2.0); // season: -1..+1
    let p_contrast = params.atmosphere.pressure_contrast;

    // 3. Mean Sea-Level Pressure (hPa) & ITCZ weight
    let (raw_pressure, (itcz_weight, sinking)): (Vec<[f32; K]>, (Vec<[f32; K]>, Vec<[f32; K]>)) = (0..n)
        .into_par_iter()
        .map(|i| {
            let p = mesh.positions[i];
            let lat = mesh.lats[i];
            let [ls] = land_smooth[i];

            // Land-sea thermal pressure anomalies (Monsoons & Continental Highs/Lows)
            let lat_deg = lat.abs().to_degrees();
            let monsoon_band = smoothstep(5.0, 22.0, lat_deg) * (1.0 - smoothstep(48.0, 74.0, lat_deg));
            let polar_cont_band = smoothstep(28.0, 58.0, lat_deg);

            // Annual-mean continentality baseline (even at equinox, tropical land is slightly warmer,
            // high-lat continents slightly cooler, and subtropical oceans host semi-permanent highs)
            let subtrop_belt = (-((lat_deg - 30.0) / 14.0).powi(2)).exp();
            let annual_ls_dp = -3.2 * ls * (-((lat_deg - 16.0) / 16.0).powi(2)).exp()
                + 3.0 * ls * smoothstep(42.0, 72.0, lat_deg)
                + 3.6 * (1.0 - ls) * subtrop_belt;

            // Planetary Rossby wave perturbations (semi-permanent highs & lows)
            let rossby = atmo_noise.fbm(p, 3, 2.4, 2.0, 0.5) * 4.2;

            let (mut pressure, mut itcz_weight, mut sinks) = ([0.0f32; K], [0.0f32; K], [0.0f32; K]);
            for (s, season) in phases.into_iter().enumerate() {
                let declination = tilt_rad * season;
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

                // Hemisphere seasonal thermal forcing: positive in summer hemisphere, negative in winter
                let hemi_season = lat.signum() * seasonality(season);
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

                let mslp = 1013.25 + (zonal_dp + thermal_dp + annual_ls_dp + rossby) * p_contrast;

                // ITCZ convective uplift weight peaks along the thermal equator
                let itcz_width = (13.0 / (n_cells / 3.0).sqrt()).clamp(7.0, 22.0);
                let itcz = (-((abs_eff.to_degrees()) / itcz_width).powi(2)).exp();

                // Mostly between 18 & 32 degrees of latitude on the Earth. It follows the sun far less than rains do.
                let edge = (lat - 0.25 * declination).abs() * n_cells / std::f32::consts::FRAC_PI_2;
                let sinking = smoothstep(0.42, 0.72, edge) * (1.0 - smoothstep(0.90, 1.15, edge));

                (pressure[s], itcz_weight[s], sinks[s]) = (mslp.clamp(965.0, 1055.0), itcz, sinking);
            }
            (pressure, (itcz_weight, sinks))
        })
        .unzip();

    // Smooth MSLP to synoptic scale so geostrophic derivatives are clean and artifact-free
    let pressure_hpa = smooth_scalar(mesh, raw_pressure, 3 * subdiv_scale, 0.65);

    // 4. Geostrophic + Ekman Friction Surface Wind Solver + Orographic Deflection
    let oro_strength = params.atmosphere.orographic_strength;
    let rho_air = 1.225f32;

    let (raw_wind, orographic_precip): (Vec<Flows<K>>, Vec<[f32; K]>) = (0..n)
        .into_par_iter()
        .map(|i| {
            let p = mesh.positions[i];
            let lat = mesh.lats[i];
            let (east, north) = p.tangent_basis();

            let pressure_slopes = gradients_en(mesh, |j| pressure_hpa[j], i, radius_m);
            // Orographic barrier interaction (elevation gradient in m/m)
            let [(dh_e, dh_n)] = gradients_en(mesh, |j| elev_smooth[j], i, radius_m);
            let slope_mag = (dh_e * dh_e + dh_n * dh_n).sqrt();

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
            let (mut winds, mut precip) = ([Vec3::ZERO; K], [0.0f32; K]);
            for s in 0..K {
                // Pressure gradient in Pa / m (1 hPa = 100 Pa)
                let (dp_e_hpa, dp_n_hpa) = pressure_slopes[s];
                let gx = dp_e_hpa * 100.0;
                let gy = dp_n_hpa * 100.0;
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

                (winds[s], precip[s]) = (east * vx + north * vy, oro);
            }
            ([winds.map(|v| v.x), winds.map(|v| v.y), winds.map(|v| v.z)], precip)
        })
        .unzip();

    // Lightly smooth surface winds for coherent streamlines
    let wind_vec = smooth_tangent_vec(mesh, raw_wind, subdiv_scale.min(2), 0.45);
    let wind_speed_ms: Vec<[f32; K]> = wind_vec.par_iter().map(|v| from_fn(|s| flow(v, s).length())).collect();

    // 5. Classify dominant circulation zone for each cell
    let wind_zone: Vec<[WindZone; K]> = (0..n)
        .into_par_iter()
        .map(|i| {
            let lat = mesh.lats[i];
            let [ls] = land_smooth[i];
            let (east, _north) = mesh.positions[i].tangent_basis();
            let abs_lat_deg = lat.abs().to_degrees();
            from_fn(|s| {
                let itcz = itcz_weight[i][s];
                let pres = pressure_hpa[i][s];
                let u_east = flow(&wind_vec[i], s).dot(east);
                let spd = wind_speed_ms[i][s];
                let hemi_season = lat.signum() * seasonality(phases[s]);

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
        })
        .collect();

    Winds { wind_vec, wind_speed_ms, pressure_hpa, wind_zone, itcz_weight, sinking, orographic_precip }
}

/// Winds that blow towards a cell. They stay the same while they carry heat & water over dozens of steps.
struct Inflow<const K: usize> {
    /// Speed of that of each neighbor, in the order of `neighbors_of`, and 0 if it is too weak
    blows: [[f32; K]; 6],
    sum: [f32; K],
}

/// Those stronger than `least`.
fn inflow<const K: usize>(mesh: &SphereMesh, wind_vec: &[Flows<K>], least: f32) -> Vec<Inflow<K>> {
    (0..mesh.cell_count())
        .into_par_iter()
        .map(|i| {
            let mut flow = Inflow { blows: [[0.0f32; K]; 6], sum: [0.0f32; K] };
            for (blows, &nb) in flow.blows.iter_mut().zip(mesh.neighbors_of(i)) {
                let to_i = mesh.positions[i] - mesh.positions[nb as usize];
                let (far, [x, y, z]) = (to_i.length().max(1e-6), &wind_vec[nb as usize]);
                for s in 0..K {
                    let blow = (x[s] * to_i.x + y[s] * to_i.y + z[s] * to_i.z) / far;
                    blows[s] = if blow > least { blow } else { 0.0 };
                    flow.sum[s] += blows[s];
                }
            }
            flow
        })
        .collect()
}

impl<const K: usize> Inflow<K> {
    /// Sum of what these winds carry from the neighbors.
    #[inline(always)]
    fn carry(&self, [a, b, c, d, e, f]: [&[f32; K]; 6]) -> [f32; K] {
        let w = &self.blows;
        from_fn(|s| 0.0 + w[0][s] * a[s] + w[1][s] * b[s] + w[2][s] * c[s] + w[3][s] * d[s] + w[4][s] * e[s] + w[5][s] * f[s])
    }
}

/// Carries the heat anomaly of the sea inland along the wind, fading over ~900 km.
fn carry_sea_heat<const K: usize>(
    mesh: &SphereMesh,
    params: &WorldParams,
    elev: &ElevationState,
    wind_vec: &[Flows<K>],
    ocean: &OceanState,
) -> Vec<[f32; K]> {
    let keep = (-mesh.avg_edge_rad * params.planet.radius_km / 900.0).exp();
    let inflow = inflow(mesh, wind_vec, 0.0);
    let air: Vec<[f32; K]> = ocean.heat_anomaly_c.iter().map(|&c| [c; K]).collect();
    sweep(mesh, air, 9 * subdivision_scale(mesh), |i, own, nbs, last| {
        if elev.elevation_m[i] <= 0.0 {
            return *own;
        }
        let (w_sum, upwind) = (&inflow[i].sum, inflow[i].carry(nbs));
        let around = total(nbs, last);
        from_fn(|s| {
            let around = around[s] / (5.0 + last);
            // Sea breezes mix the coast even when the main wind blows offshore.
            let main_wind = if w_sum[s] > 0.2 { upwind[s] / w_sum[s] } else { around };
            lerp(around, main_wind, 0.65) * keep
        })
    })
}

/// Humidity that soils & plants keep up far from any sea, compared with the air over a sea of the same
/// warmth. About 40 % of the rain of continents comes from their own evaporation (van der Ent 2010).
const SOIL_VAPOR: f32 = 0.36;

/// Rough temperature of the water that feeds the air, `lat_norm` going from 0 at the equator to 1 at the poles.
#[inline]
fn usual_sea_c(lat_norm: f32) -> f32 {
    lerp(29.0, -20.0, lat_norm.powf(1.5))
}

/// The same with the heat that currents bring. Sea water never gets colder than its freezing point.
#[inline]
fn evaporating_sea_c(usual_c: f32, heat_anomaly_c: f32) -> f32 {
    (usual_c + heat_anomaly_c).max(FREEZING_C)
}

/// What the humidity of a cell follows, from one step to the next
struct Air<const K: usize> {
    /// Share that rains
    rain_rate: [f32; K],
    /// At sea, the humidity that it recharges the air to. Over land, the share that goes on...
    goal: [f32; K],
    /// ... and what soils & plants add to it.
    soil: [f32; K],
}

/// Humidity of a cell after one more step, and the rain that falls there.
#[inline(always)]
fn step<const K: usize>(air: &Air<K>, inflow: &Inflow<K>, at_sea: bool, own: &[f32; K], nbs: [&[f32; K]; 6], last: f32) -> [[f32; K]; 2] {
    // Upwind gathering: neighbors whose wind blows toward the cell
    let (w_sum, q_upwind) = (&inflow.sum, inflow.carry(nbs));
    let around = total(nbs, last);
    let q_in: [f32; K] = from_fn(|s| {
        let blown = lerp(own[s], q_upwind[s] / w_sum[s], 0.78);
        // Calm zone (ITCZ doldrums / high pressure center): gentle isotropic mixing
        let calm = lerp(own[s], around[s] / (5.0 + last), 0.35);
        if w_sum[s] > 1e-4 { blown } else { calm }
    });
    if at_sea {
        // Ocean: recharge atmospheric humidity toward sea-surface evaporation equilibrium
        let q_next: [f32; K] = from_fn(|s| lerp(q_in[s], air.goal[s], 0.42));
        [q_next, from_fn(|s| (q_next[s] * air.rain_rate[s]).clamp(0.0, 1.0))]
    } else {
        [from_fn(|s| (q_in[s] * air.goal[s] + air.soil[s]).clamp(0.02, 1.0)), from_fn(|s| (q_in[s] * air.rain_rate[s]).clamp(0.0, 1.0))]
    }
}

/// Moisture & heat carried by the winds of `winds` over the sea surface of `ocean`.
fn run_air_masses<const K: usize>(
    mesh: &SphereMesh,
    params: &WorldParams,
    elev: &ElevationState,
    winds: Winds<K>,
    ocean: &OceanState,
) -> Vec<AtmoOceanState> {
    let Winds { wind_vec, wind_speed_ms, pressure_hpa, wind_zone, itcz_weight, sinking, orographic_precip } = winds;
    let n = mesh.cell_count();
    let subdiv_scale = subdivision_scale(mesh);
    let sea_heat = carry_sea_heat(mesh, params, elev, &wind_vec, ocean);
    // Air chilled from below by cold water is stable: clouds stay low and hardly rain, which
    // makes fog and hyper-arid coasts (Atacama, Namib). Only matters where the sun is strong.
    let cold_coast: Vec<[f32; K]> = (0..n)
        .into_par_iter()
        .map(|i| {
            let lat_deg = mesh.lats[i].abs().to_degrees();
            sea_heat[i].map(|heat| smoothstep(2.0, 5.5, -heat) * (1.0 - smoothstep(36.0, 52.0, lat_deg)))
        })
        .collect();

    // 6. Iterative Upwind Spherical Advection of Atmospheric Moisture & Thermal Anomalies
    // Compute baseline sea-surface evaporation potential (Clausius-Clapeyron proxy)
    let vapor: Vec<[f32; K]> = (0..n)
        .into_par_iter()
        .map(|i| {
            let lat_norm = (mesh.lats[i].abs() / std::f32::consts::FRAC_PI_2).clamp(0.0, 1.0);
            let usual_c = usual_sea_c(lat_norm);
            sea_heat[i].map(|heat| {
                let evap = smoothstep(-14.0, 26.0, evaporating_sea_c(usual_c, heat)) * 0.82 + 0.16;
                if elev.elevation_m[i] <= 0.0 {
                    evap
                } else {
                    evap * SOIL_VAPOR
                }
            })
        })
        .collect();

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
    let airs: Vec<Air<K>> = (0..n)
            .into_par_iter()
            .map(|i| {
                let h = elev.elevation_m[i];
                let lat_norm = (mesh.lats[i].abs() / std::f32::consts::FRAC_PI_2).clamp(0.0, 1.0);
                let usual_c = usual_sea_c(lat_norm);
                // Storms are born along the front, then drift & die towards the pole: rain fades
                // slowly on that side, and falls more easily there.
                let past_front = mesh.lats[i].abs().to_degrees() - front_lat;
                let front = (-(past_front / if past_front > 0.0 { 35.0 } else { 15.0 }).powi(2)).exp();
                let storms = front * (0.34 + 0.80 * smoothstep(-5.0, 10.0, past_front));

                let mut air = Air { rain_rate: [0.0; K], goal: [0.0; K], soil: [0.0; K] };
                for s in 0..K {
                    let pres = pressure_hpa[i][s];
                    let itcz = itcz_weight[i][s];
                    let oro = orographic_precip[i][s];
                    let (sea_heat, cold_coast) = (sea_heat[i][s], cold_coast[i][s]);

                    // Low pressure (cyclonic uplift) enhances precipitation; high pressure (subsidence) suppresses it
                    let low_uplift = smoothstep(1015.0, 996.0, pres);
                    let high_suppress = smoothstep(1016.0, 1030.0, pres);
                    let evap_cap = smoothstep(-14.0, 26.0, evaporating_sea_c(usual_c, sea_heat)) * 0.84 + 0.14;
                    let warm_sea = smoothstep(0.8, 5.0, sea_heat);

                    (air.rain_rate[s], air.goal[s], air.soil[s]) = if h <= 0.0 {
                        let rain_rate = ((0.32 + 0.55 * itcz + 0.36 * low_uplift - 0.34 * high_suppress
                            + 0.16 * warm_sea)
                            * (1.0 - 0.75 * cold_coast))
                            .clamp(0.03, 1.15);
                        (rain_rate, evap_cap + 0.12 * warm_sea, 0.0)
                    } else {
                        // Land: windward orographic uplift triggers heavy rain & depletes downwind vapor!
                        let oro_rain = oro.max(0.0) * 0.85;
                        let lee_dry = (-oro).max(0.0) * 0.45;
                        let height_loss = smoothstep(1200.0, 4800.0, h) * 0.0009;

                        // Sinking air holds clouds down & dries the ground, but where a warm sea feeds storms: the west & the
                        // middle of continents are deserts there, not their east.
                        let sinking = sinking[i][s] * (1.0 - warm_sea);
                        let rain_rate = ((0.46
                            + 1.4 * itcz
                            + 0.40 * low_uplift
                            + storms
                            + oro_rain
                            - 0.34 * high_suppress
                            - lee_dry
                            + 0.16 * warm_sea)
                            * (1.0 - 0.85 * cold_coast)
                            * (1.0 - 0.55 * sinking))
                            .clamp(0.02, 1.6);

                        // Deplete vapor passing over windward mountains & dry interiors
                        let loss = base_loss + oro_rain * 0.0035 + height_loss;
                        let soil = SOIL_VAPOR * evap_cap * (1.0 - (-base_loss * step_km).exp());
                        (rain_rate, (-loss * step_km).exp(), soil)
                    };
                }
                air
            })
            .collect();

    let blowing = inflow(mesh, &wind_vec, 0.15);
    // Rain only counts from the middle on, once the air has come far enough.
    let early = advect_iters / 2;
    let vapor = sweep(mesh, vapor, early, |i, own, nbs, last| step(&airs[i], &blowing[i], elev.elevation_m[i] <= 0.0, own, nbs, last)[0]);
    let vapor = vapor.into_par_iter().map(|v| [v, [0.0; K]]).collect();
    let fallen: Vec<[[f32; K]; 2]> = sweep(mesh, vapor, advect_iters - early, |i, [own, sum], nbs, last| {
        let [vapor, rain] = step(&airs[i], &blowing[i], elev.elevation_m[i] <= 0.0, own, nbs.map(|nb| &nb[0]), last);
        [vapor, from_fn(|s| sum[s] + rain[s])]
    });
    let accum_count = (advect_iters - advect_iters / 2).max(1) as f32;
    let advected_raw: Vec<[f32; K]> = fallen
        .par_iter()
        .map(|[_, sums]| sums.map(|s| (s / accum_count).clamp(0.0, 1.0)))
        .collect();
    let advected_moisture = smooth_scalar(mesh, advected_raw, subdiv_scale.min(2), 0.45);

    // 7. Wind-driven Thermal Advection (warm/cold air masses blowing from oceans or latitudes)
    let t_iters = (6 * subdiv_scale).clamp(8, 22);
    let local_heat: Vec<[f32; K]> = (0..n)
        .into_par_iter()
        .map(|i| {
            let p = mesh.positions[i];
            let (_east, north) = p.tangent_basis();
            from_fn(|s| {
                // Meridional wind brings warmer air poleward or colder air equatorward
                let v_north = flow(&wind_vec[i], s).dot(north);
                let poleward = v_north * mesh.lats[i].signum();
                // Poleward flow (positive) warms; equatorward flow (negative) cools
                let local_merid = (poleward / 14.0).clamp(-1.0, 1.0) * 4.2;
                // Foehn warming on leeward mountain slopes
                let foehn = (-orographic_precip[i][s]).max(0.0) * 2.8;
                local_merid + foehn
            })
        })
        .collect();
    let blowing = inflow(mesh, &wind_vec, 0.2);
    let t_adv = sweep(mesh, vec![[0.0f32; K]; n], t_iters, |i, own, nbs, _| {
        let (w_sum, t_up) = (&blowing[i].sum, blowing[i].carry(nbs));
        from_fn(|s| {
            let carried = if w_sum[s] > 1e-4 { t_up[s] / w_sum[s] } else { own[s] };
            lerp(carried, local_heat[i][s], 0.28).clamp(-8.0, 8.0)
        })
    });
    let wind_temp_advection_c = smooth_scalar(mesh, t_adv, subdiv_scale.min(2), 0.5);

    // 8. Fog: moist air over cold water, blown onto low coasts
    let fog = |i: usize, s: usize| cold_coast[i][s] * (1.0 - smoothstep(500.0, 1100.0, elev.elevation_m[i]));

    (0..K)
        .into_par_iter()
        .map(|s| {
            let field = |seasons: &[[f32; K]]| seasons.iter().map(|v| v[s]).collect();
            AtmoOceanState {
                wind_vec: wind_vec.iter().map(|v| flow(v, s)).collect(),
                wind_speed_ms: field(&wind_speed_ms),
                pressure_hpa: field(&pressure_hpa),
                wind_zone: wind_zone.iter().map(|v| v[s]).collect(),
                itcz_weight: field(&itcz_weight),
                orographic_precip: field(&orographic_precip),
                advected_moisture: field(&advected_moisture),
                wind_temp_advection_c: field(&wind_temp_advection_c),
                ocean_temp_anomaly_c: field(&sea_heat),
                coastal_fog: (0..n).map(|i| fog(i, s)).collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::WorldPipeline;
    use world_core::{Biome, WorldParams};

    /// Every world like the Earth has a great hot desert in one piece, not crumbs lost in the steppes.
    #[test]
    fn great_hot_deserts_lie_in_the_subtropics() {
        let deserts = std::thread::scope(|s| {
            ["terra-001", "alpha", "beta", "gamma", "delta"]
                .map(|seed| {
                    s.spawn(move || {
                        let mut params = WorldParams::from_preset("terrestre", seed);
                        params.mesh.subdivision = 6;
                        let w = WorldPipeline::new().generate(params);
                        let hot = |i: usize| w.elevation.elevation_m[i] > 0.0 && w.surface.cells[i].biome == Biome::SubtropicalDesert;
                        let km2 = |i: usize| w.mesh.areas[i] * 6371.0 * 6371.0 / 1e6;
                        let n = w.mesh.cell_count();
                        let land: f32 = (0..n).filter(|&i| w.elevation.elevation_m[i] > 0.0).map(km2).sum();
                        let mut seen = vec![false; n];
                        let (mut largest, mut all) = (0.0f32, 0.0f32);
                        for start in 0..n {
                            if seen[start] || !hot(start) {
                                continue;
                            }
                            seen[start] = true;
                            let (mut patch, mut area) = (vec![start], 0.0);
                            while let Some(i) = patch.pop() {
                                area += km2(i);
                                for &nb in w.mesh.neighbors_of(i) {
                                    let nb = nb as usize;
                                    if !seen[nb] && hot(nb) {
                                        seen[nb] = true;
                                        patch.push(nb);
                                    }
                                }
                            }
                            largest = largest.max(area);
                            all += area;
                        }
                        (seed, largest, all / land)
                    })
                })
                .map(|run| run.join().unwrap())
        });
        for (seed, largest, _) in deserts {
            assert!(largest > 3.5, "{seed}: {deserts:?}");
        }
        // About 14 % of the land of the Earth
        let share = deserts.iter().map(|d| d.2).sum::<f32>() / deserts.len() as f32;
        assert!((0.10..0.20).contains(&share), "{deserts:?}");
    }
}
