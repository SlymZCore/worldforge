//! Wind-driven ocean circulation and the heat it carries.
//!
//! 1. Gyres: Stommel's vorticity balance `r lap(psi) + beta dpsi/dx = curl(wind stress) / (rho H)`
//!    in every basin closed by the continents. The variation of the Coriolis force with latitude
//!    crowds the return flow into narrow, fast western boundary currents.
//! 2. Upwelling: the wind pushes surface water to its right (left in the south). Where that is
//!    away from a coast, or on both sides of the equator, cold deep water rises.
//! 3. Heat: currents carry the surface temperature while the atmosphere pulls it back to the
//!    value expected at that latitude. The difference is the ocean's effect on climate.

use rayon::prelude::*;
use world_core::math::{smoothstep, Vec3};
use world_core::{SphereMesh, WorldParams};

const WATER_DENSITY: f32 = 1025.0;
/// Depth moved by the gyres (m), and how much faster the surface flows than that layer.
const GYRE_DEPTH_M: f32 = 500.0;
const SURFACE_BOOST: f32 = 3.0;
/// Width of western boundary currents (m), kept above what the mesh can resolve.
const BOUNDARY_WIDTH_M: f32 = 150_000.0;
const GYRE_SWEEPS: usize = 130;
/// Over-shooting each update speeds up convergence (1 = none; diverges around 1.9).
const OVER_RELAXATION: f32 = 1.7;
const HEAT_SWEEPS: usize = 220;
/// Rate at which the atmosphere restores the surface temperature (1/s, about 115 days).
const AIR_RESTORING: f32 = 1.0e-7;
/// Cooling rate of a full-strength upwelling (1/s).
const UPWELLING_RATE: f32 = 2.4e-7;
/// Poleward surface drift (m/s) feeding the dense water that sinks at high latitudes.
const OVERTURNING_DRIFT: f32 = 0.045;
/// Horizontal mixing by eddies (m2/s).
const EDDY_MIXING: f32 = 1200.0;
/// Sea water freezes at this temperature.
pub const FREEZING_C: f32 = -1.8;

/// Circulation averaged over the year: gyres take years to adjust, so they ignore the season.
#[derive(Clone, Debug)]
pub struct OceanState {
    /// Surface current in m/s, tangent to the sphere; zero on land.
    pub current: Vec<Vec3>,
    /// Warming (+) or cooling (-) of the sea surface by currents & upwelling, in deg C.
    pub heat_anomaly_c: Vec<f32>,
    /// Strength of cold deep water rising to the surface, in `[0, 1]`.
    pub upwelling: Vec<f32>,
}

/// Share of the sea covered by ice, from the air temperature above it.
#[inline]
pub fn sea_ice_cover(air_c: f32) -> f32 {
    smoothstep(-1.6, -6.0, air_c)
}

/// Sea surface temperature: water stays liquid under the ice.
#[inline]
pub fn sea_surface_c(air_c: f32) -> f32 {
    air_c.max(FREEZING_C)
}

#[derive(Clone, Copy, Default)]
struct Link {
    cell: u32,
    dx: f32,
    dy: f32,
    dist: f32,
}

/// `wind` is the annual-mean surface wind (m/s); `rest_c(i)` the sea temperature expected at a
/// cell without any current.
pub fn run_ocean(
    mesh: &SphereMesh,
    params: &WorldParams,
    elevation_m: &[f32],
    wind: &[Vec3],
    rest_c: impl Fn(usize) -> f32 + Sync,
) -> OceanState {
    let n = mesh.cell_count();
    let radius = params.planet.radius_km * 1000.0;
    let omega = 2.0 * std::f32::consts::PI / (params.planet.rotation_hours * 3600.0);
    let is_sea = |i: usize| elevation_m[i] <= 0.0;
    let cell_m = mesh.avg_edge_rad * radius;

    let all_links: Vec<[Link; 6]> = (0..n)
        .into_par_iter()
        .map(|i| {
            let mut links = [Link::default(); 6];
            if is_sea(i) {
                let p = mesh.positions[i];
                let (east, north) = p.tangent_basis();
                for (link, &nb) in links.iter_mut().zip(mesh.neighbors_of(i)) {
                    let d = (mesh.positions[nb as usize] - p) * radius;
                    let (dx, dy) = (d.dot(east), d.dot(north));
                    *link = Link { cell: nb, dx, dy, dist: (dx * dx + dy * dy).sqrt().max(1.0) };
                }
            }
            links
        })
        .collect();
    let links = |i: usize| &all_links[i][..if is_sea(i) { mesh.neighbors_of(i).len() } else { 0 }];
    let stress = |v: Vec3| v * (1.225 * 0.0013 * v.length());

    // ---- 1. Gyres ----
    let beta_ref = 2.0 * omega / radius;
    let friction = beta_ref * 0.8 * BOUNDARY_WIDTH_M.max(1.8 * cell_m);
    // Planetary waves carry the signal westward: sweeping that way converges in few passes. Cells are numbered in that
    // order, all land being the last one: those next to each other are then close in memory.
    let mut cells: Vec<u32> = (0..n as u32).into_par_iter().filter(|&i| is_sea(i as usize)).collect();
    cells.par_sort_unstable_by(|&a, &b| mesh.lons[b as usize].total_cmp(&mesh.lons[a as usize]).then(a.cmp(&b)));
    let ashore = cells.len() as u32;
    let mut number = vec![ashore; n];
    cells.iter().zip(0..).for_each(|(&i, k)| number[i as usize] = k);
    let number = |cell: u32| number[cell as usize];
    struct Row {
        /// Neighbors & how hard each one pulls, 0 for a missing one
        from: [u32; 6],
        pull: [f32; 6],
        inv_sum: f32,
        forcing: f32,
    }
    let rows: Vec<Row> = cells
        .par_iter()
        .map(|&i| {
            let i = i as usize;
            let (east, north) = mesh.positions[i].tangent_basis();
            let own = stress(wind[i]);
            // Rotation of the wind stress. The wind over land is slowed by the ground, not by the
            // sea: ignore it, or every coast would spin its own eddy.
            let (mut sxx, mut syy, mut sxy) = (0.0f32, 0.0f32, 0.0f32);
            let (mut sx_n, mut sy_n, mut sx_e, mut sy_e) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for l in links(i) {
                let j = l.cell as usize;
                let diff = if is_sea(j) { stress(wind[j]) - own } else { Vec3::ZERO };
                let (de, dn) = (diff.dot(east), diff.dot(north));
                sxx += l.dx * l.dx;
                syy += l.dy * l.dy;
                sxy += l.dx * l.dy;
                sx_n += l.dx * dn;
                sy_n += l.dy * dn;
                sx_e += l.dx * de;
                sy_e += l.dy * de;
            }
            let det = (sxx * syy - sxy * sxy).max(1.0);
            let curl = (syy * sx_n - sxy * sy_n) / det - (sxx * sy_e - sxy * sx_e) / det;

            let beta = beta_ref * mesh.lats[i].cos();
            let east_sq: f32 = links(i).iter().map(|l| l.dx.max(0.0).powi(2)).sum();
            let k = links(i).len() as f32;
            let (mut from, mut pull) = ([ashore; 6], [0.0f32; 6]);
            for (l, (from, pull)) in links(i).iter().zip(from.iter_mut().zip(&mut pull)) {
                let diffusion = friction * 4.0 / (k * l.dist * l.dist);
                (*from, *pull) = (number(l.cell), diffusion + beta * l.dx.max(0.0) / east_sq.max(1.0));
            }
            let inv_sum = 1.0 / pull.iter().sum::<f32>();
            let forcing = curl / (WATER_DENSITY * GYRE_DEPTH_M);
            Row { from, pull, inv_sum, forcing }
        })
        .collect();
    let mut psi = vec![0.0f32; cells.len() + 1];
    for _ in 0..GYRE_SWEEPS {
        for (k, row) in rows.iter().enumerate() {
            let sum: f32 = row.from.iter().zip(&row.pull).map(|(&j, &a)| a * psi[j as usize]).sum();
            psi[k] += OVER_RELAXATION * ((sum - row.forcing) * row.inv_sum - psi[k]);
        }
    }
    let psi: Vec<f32> = (0..n as u32).into_par_iter().map(|i| psi[number(i) as usize]).collect();

    // ---- Surface current: gyre + direct wind drift ----
    let (current, upwelling): (Vec<Vec3>, Vec<f32>) = (0..n)
        .into_par_iter()
        .map(|i| {
            if !is_sea(i) {
                return (Vec3::ZERO, 0.0);
            }
            let (east, north) = mesh.positions[i].tangent_basis();
            let lat = mesh.lats[i];
            let lat_deg = lat.to_degrees();
            let (mut sxx, mut syy, mut sxy, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
            let mut to_land = (0.0f32, 0.0f32);
            for l in links(i) {
                let j = l.cell as usize;
                let df = psi[j] - psi[i];
                sxx += l.dx * l.dx;
                syy += l.dy * l.dy;
                sxy += l.dx * l.dy;
                sx += l.dx * df;
                sy += l.dy * df;
                if !is_sea(j) {
                    to_land.0 += l.dx / l.dist;
                    to_land.1 += l.dy / l.dist;
                }
            }
            let det = (sxx * syy - sxy * sxy).max(1.0);
            let psi_x = (syy * sx - sxy * sy) / det;
            let psi_y = (sxx * sy - sxy * sx) / det;

            // Wind drift, turned by the Coriolis force away from the equator.
            let (we, wn) = (wind[i].dot(east), wind[i].dot(north));
            let turn = 0.785 * lat.signum() * smoothstep(0.0, 8.0, lat_deg.abs());
            let (s, c) = turn.sin_cos();
            let mut u = -psi_y * SURFACE_BOOST + 0.012 * (we * c + wn * s);
            let mut v = psi_x * SURFACE_BOOST + 0.012 * (wn * c - we * s);
            // Warm poleward currents ride on a thick warm layer: what rises there is not cold.
            let warm_layer = smoothstep(0.02, 0.35, v * lat.signum());
            let abs_lat = lat_deg.abs();
            let sinking = smoothstep(30.0, 46.0, abs_lat) * (1.0 - smoothstep(66.0, 78.0, abs_lat));
            v += OVERTURNING_DRIFT * sinking * lat.signum();

            // Ekman transport (m2/s) moves at a right angle to the wind stress.
            let tau = stress(wind[i]);
            let (te, tn) = (tau.dot(east), tau.dot(north));
            let f = 2.0 * omega * lat.sin().abs().max(0.07) * lat.signum();
            let (ekman_e, ekman_n) = (tn / (WATER_DENSITY * f), -te / (WATER_DENSITY * f));
            let shore = (to_land.0.powi(2) + to_land.1.powi(2)).sqrt();
            let mut rising = 0.0f32;
            if shore > 0.3 {
                let (nx, ny) = (to_land.0 / shore, to_land.1 / shore);
                let offshore = -(ekman_e * nx + ekman_n * ny);
                rising = (offshore / 2.6).clamp(0.0, 1.0) * (shore / 1.2).min(1.0) * (1.0 - 0.9 * warm_layer);
                // Water cannot flow into the coast.
                let into = (u * nx + v * ny).max(0.0);
                u -= into * nx;
                v -= into * ny;
            }
            let equator = (-(lat_deg / 2.2).powi(2)).exp() * (-we / 7.0).clamp(0.0, 1.0) * 0.35;

            let speed = (u * u + v * v).sqrt();
            let limit = if speed > 1e-5 { 2.4 * (speed / 2.4).tanh() / speed } else { 1.0 };
            ((east * u + north * v) * limit, rising.max(equator))
        })
        .unzip();

    // ---- 3. Heat transport ----
    let rest: Vec<f32> = cells.par_iter().map(|&i| rest_c(i as usize)).collect();
    /// What reaches a cell, its neighbors being known by their numbers: missing ones bring nothing.
    struct Inflow {
        from: [u32; 6],
        rates: [f32; 6],
        /// Sum of all rates, and the heat that comes from the air & the depths
        rate: f32,
        heat: f32,
    }
    let inflow: Vec<Inflow> = cells
        .par_iter()
        .zip(&rest)
        .enumerate()
        .map(|(own, (&i, &rest))| {
            let i = i as usize;
            let (east, north) = mesh.positions[i].tangent_basis();
            let deep = if rest > 4.0 { 4.0 + 0.45 * (rest - 4.0) } else { rest };
            let rising = upwelling[i] * UPWELLING_RATE;
            let mut flow = Inflow { from: [own as u32; 6], rates: [0.0; 6], rate: AIR_RESTORING + rising, heat: AIR_RESTORING * rest + rising * deep };
            let k = links(i).len() as f32;
            for (at, l) in links(i).iter().filter(|l| is_sea(l.cell as usize)).enumerate() {
                let mean = (current[i] + current[l.cell as usize]) * 0.5;
                let toward = -(mean.dot(east) * l.dx + mean.dot(north) * l.dy) / l.dist;
                let rate = toward.max(0.0) * 4.0 / (k * l.dist) + EDDY_MIXING * 4.0 / (k * l.dist * l.dist);
                (flow.from[at], flow.rates[at]) = (number(l.cell), rate);
                flow.rate += rate;
            }
            flow
        })
        .collect();
    let mut temp = rest.clone();
    let mut next = temp.clone();
    // On a thread of the pool, each pass follows the one before at once.
    rayon::scope(|_| {
        for _ in 0..HEAT_SWEEPS {
            next.par_iter_mut().zip(&inflow).for_each(|(out, flow)| {
                *out = flow.from.iter().zip(&flow.rates).fold(flow.heat, |heat, (&j, r)| heat + r * temp[j as usize]) / flow.rate;
            });
            std::mem::swap(&mut temp, &mut next);
        }
    });
    let anomaly = |k: usize| (temp[k] - rest[k]).clamp(-12.0, 14.0);
    let heat_anomaly_c = (0..n as u32).into_par_iter().map(|i| if number(i) == ashore { 0.0 } else { anomaly(number(i) as usize) }).collect();

    OceanState { current, heat_anomaly_c, upwelling }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WorldPipeline, WorldSnapshot};

    fn world(subdivision: u32, edit: impl Fn(&mut WorldParams)) -> WorldSnapshot {
        let mut p = WorldParams::default();
        p.mesh.subdivision = subdivision;
        edit(&mut p);
        WorldPipeline::new().generate(p)
    }

    /// Mean of `value` over the sea near the western or eastern shore of wide basins.
    fn near_shore(w: &WorldSnapshot, west: bool, lats: (f32, f32), value: impl Fn(usize) -> f32) -> f32 {
        let h = &w.elevation.elevation_m;
        let step = w.mesh.avg_edge_rad;
        let land_within = |i: usize, sign: f32, hops: usize| {
            let (east, _) = w.mesh.positions[i].tangent_basis();
            let (mut p, mut c) = (w.mesh.positions[i], i);
            (0..hops).any(|_| {
                p = (p + east * (sign * step)).normalize();
                c = w.mesh.nearest_cell_from(p, c);
                h[c] > 0.0
            })
        };
        let side = if west { -1.0 } else { 1.0 };
        let (mut sum, mut count) = (0.0f32, 0);
        for i in 0..h.len() {
            let lat = w.mesh.lats[i].abs().to_degrees();
            if h[i] <= 0.0 && lat > lats.0 && lat < lats.1 && land_within(i, side, 2) && !land_within(i, -side, 14) {
                sum += value(i);
                count += 1;
            }
        }
        assert!(count > 20, "Too few cells: {count}");
        sum / count as f32
    }

    #[test]
    fn warm_fast_currents_in_the_west_cold_ones_in_the_east() {
        let w = world(6, |_| {});
        let o = &w.ocean;
        let poleward = |i: usize| {
            let (_, north) = w.mesh.positions[i].tangent_basis();
            o.current[i].dot(north) * w.mesh.lats[i].signum()
        };
        let subtropics = (18.0, 36.0);
        let (vw, ve) = (near_shore(&w, true, subtropics, poleward), near_shore(&w, false, subtropics, poleward));
        assert!(vw > 0.2, "Western boundary current should run poleward: {vw}");
        assert!(ve < -0.05, "Eastern boundary current should run equatorward: {ve}");
        assert!(vw > -ve, "Western currents should be faster: {vw} vs {ve}");
        let heat = |i: usize| o.heat_anomaly_c[i];
        let (tw, te) = (near_shore(&w, true, subtropics, heat), near_shore(&w, false, subtropics, heat));
        assert!(tw > te + 2.0, "Western shores should be warmer: {tw} vs {te}");
        let (tw, te) = (near_shore(&w, true, (45.0, 62.0), heat), near_shore(&w, false, (45.0, 62.0), heat));
        assert!(te > tw + 1.0, "High latitudes should be milder in the east: {te} vs {tw}");
    }

    #[test]
    fn cold_foggy_coasts_are_dry() {
        let w = world(6, |_| {});
        // Against other coasts: the heart of continents is dry for other reasons.
        let h = &w.elevation.elevation_m;
        let coastal = |i: usize| w.mesh.neighbors_of(i).iter().any(|&nb| h[nb as usize] <= 0.0);
        let mean = |foggy: bool| {
            let v: Vec<f32> = (0..w.mesh.cell_count())
                .filter(|&i| {
                    let lat = w.mesh.lats[i].abs().to_degrees();
                    h[i] > 0.0 && lat > 8.0 && lat < 35.0 && (foggy || coastal(i))
                        && (w.atmo_ocean.coastal_fog[i] > 0.6) == foggy
                })
                .map(|i| w.annual_climate.moisture[i])
                .collect();
            assert!(v.len() > 20);
            v.iter().sum::<f32>() / v.len() as f32
        };
        assert!(mean(true) < 0.7 * mean(false), "{} vs {}", mean(true), mean(false));
    }

    #[test]
    fn circulation_stays_stable_on_extreme_planets() {
        for (hours, radius) in [(6.0, 15000.0), (6.0, 1500.0), (240.0, 1500.0), (240.0, 15000.0)] {
            let w = world(5, |p| {
                p.planet.rotation_hours = hours;
                p.planet.radius_km = radius;
            });
            for i in 0..w.mesh.cell_count() {
                let speed = w.ocean.current[i].length();
                assert!(speed.is_finite() && speed <= 2.5, "{hours} h, {radius} km: {speed} m/s");
                assert!(w.climate.temperature_c[i].is_finite());
                if w.elevation.elevation_m[i] > 0.0 {
                    assert_eq!(speed, 0.0, "Current on land");
                }
            }
        }
    }

    #[test]
    fn sea_ice_follows_the_season() {
        let ice = |season: f32, north: bool| {
            let w = world(5, |p| p.atmosphere.season_phase = season);
            (0..w.mesh.cell_count())
                .filter(|&i| w.elevation.elevation_m[i] <= 0.0 && (w.mesh.lats[i] > 0.0) == north)
                .map(|i| sea_ice_cover(w.climate.temperature_c[i]) * w.mesh.areas[i])
                .sum::<f32>()
        };
        assert!(ice(-1.0, true) > 1.2 * ice(1.0, true), "Northern ice should grow in northern winter");
        assert!(ice(1.0, false) > 1.2 * ice(-1.0, false), "Southern ice should grow in southern winter");
    }
}
