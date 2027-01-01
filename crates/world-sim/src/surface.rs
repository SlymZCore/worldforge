//! Surface of each cell: climate class, biome, soil, plants, ice, and the coral reefs of the sea.
//!
//! The rules live in [`world_core::surface`]; this stage gathers what they need and computes what
//! depends on the neighborhood: the mud that rivers spread along the coasts.

use crate::lakes::LakeMap;
use crate::ocean::{sea_surface_c, OceanState};
use crate::rivers::RiverNetwork;
use rayon::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use world_core::math::smoothstep;
use world_core::state::precipitation_mm;
use world_core::surface::{reef_suitability, sea_biome, Site};
use world_core::{ClimateState, ElevationState, HydroState, Landform, SphereMesh, Surface, TectonicState, WorldParams};

/// Sinking speed of river mud, clumped by salt water (m/s).
const SETTLING: f32 = 1.0e-4;
/// Thickness of the muddy surface layer (m), and its mixing by eddies & tides (m2/s).
const PLUME_DEPTH_M: f32 = 15.0;
const PLUME_MIXING: f32 = 500.0;
/// Mud fades within a few cells: this many passes are plenty.
const PLUME_SWEEPS: usize = 40;

#[derive(Clone, Debug)]
pub struct SurfaceState {
    /// Land cells only mean something here; use `reef` & `sediment_mg_l` at sea.
    pub cells: Vec<Surface>,
    /// Altitude above which snow lasts all year (m).
    pub snowline_m: Vec<f32>,
    /// How well corals would grow in the shallows of each sea cell, in `[0, 1]`.
    pub reef: Vec<f32>,
    /// Mud brought by rivers in the surface water of each sea cell (mg/l).
    pub sediment_mg_l: Vec<f32>,
}

pub struct Inputs<'a> {
    pub mesh: &'a SphereMesh,
    pub params: &'a WorldParams,
    pub tectonics: &'a TectonicState,
    pub elevation: &'a ElevationState,
    pub climate: &'a ClimateState,
    pub hydro: &'a HydroState,
    pub rivers: &'a RiverNetwork,
    pub lakes: &'a LakeMap,
    pub ocean: &'a OceanState,
}

pub fn run_surface(w: &Inputs) -> SurfaceState {
    let n = w.mesh.cell_count();
    let h = &w.elevation.elevation_m;
    let sediment_mg_l = spread_mud(w, &river_mud_kg_s(w));
    let reef: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            // Corals live in the open sea: rivers freshen & muddy a lagoon without a way out.
            if h[i] > 0.0 || w.rivers.coast.pools.lagoon[i] {
                return 0.0;
            }
            let months = w.climate.cycle[i].warmth_c.map(|d| sea_surface_c(w.climate.temperature_c[i] + d));
            let coldest = months.iter().copied().fold(f32::MAX, f32::min);
            let warmest = months.iter().copied().fold(f32::MIN, f32::max);
            reef_suitability(coldest, warmest, sediment_mg_l[i], w.ocean.upwelling[i])
        })
        .collect();

    let lapse = w.params.climate.lapse_rate_c_per_km;
    let site = |i: usize| {
        let landform = w.hydro.landform[i];
        let is = |l: Landform| f32::from(landform == l);
        Site {
            elev_m: h[i],
            temp_c: w.climate.temperature_c[i],
            rain_mm: precipitation_mm(w.climate.moisture[i]),
            cycle: w.climate.cycle[i],
            slope: w.hydro.slope[i],
            alpine: smoothstep(350.0, 1600.0, w.tectonics.orogeny_lift_m[i]),
            alluvium: w.rivers.plain[i],
            delta: is(Landform::Delta),
            salt: w.lakes.salt[i],
            sand: 0.0, // Sand seas are smaller than cells: only the maps know them.
            lava: 0.0,
            ash: smoothstep(500.0, 1800.0, w.tectonics.hotspot_lift_m[i]),
        }
    };
    let surface = |i: usize, site: &Site| {
        let mut s = site.surface();
        if h[i] <= 0.0 {
            // The mean depth of a cell hides its shoals: call reef what lies on a shelf.
            let shelf = smoothstep(-400.0, -100.0, h[i]);
            s.biome = sea_biome(h[i], site.temp_c, reef[i] * shelf);
        }
        s
    };
    // Eight cells at a time; the last one comes again to fill the last group.
    let (cells, snowlines): (Vec<[Surface; 8]>, Vec<[f32; 8]>) = (0..n.div_ceil(8))
        .into_par_iter()
        .map(|group| {
            let cells: [usize; 8] = std::array::from_fn(|k| (8 * group + k).min(n - 1));
            let sites = cells.map(site);
            (std::array::from_fn(|k| surface(cells[k], &sites[k])), Site::snowlines_m(&sites, lapse))
        })
        .unzip();
    let (mut cells, mut snowline_m) = (cells.into_flattened(), snowlines.into_flattened());
    cells.truncate(n);
    snowline_m.truncate(n);

    SurfaceState { cells, snowline_m, reef, sediment_mg_l }
}

/// Mud reaching the sea at each coastal sea cell (kg/s), after Syvitski & Milliman (2007): large,
/// high, wet & warm catchments send more.
fn river_mud_kg_s(w: &Inputs) -> Vec<f32> {
    let n = w.mesh.cell_count();
    let h = &w.elevation.elevation_m;
    let radius_km = w.params.planet.radius_km;
    let (basin, receiver) = (&w.rivers.basin, &w.rivers.receiver);
    // Closed basins keep their mud.
    let mouths: Vec<u32> = (0..n as u32).into_par_iter().filter(|&i| h[i as usize] > 0.0 && h[receiver[i as usize] as usize] <= 0.0).collect();
    // Each thread looks for the cells of some of them.
    let some = mouths.len().div_ceil(rayon::current_num_threads()).max(1);
    let brought = mouths.par_chunks(some).flat_map_iter(|mouths| {
        // Area (km2), sum of the temperatures over it, highest point (m)
        let mut lands = vec![(0.0f32, 0.0f32, 0.0f32); mouths.len()];
        let all = mouths[0]..=mouths[mouths.len() - 1];
        for i in (0..n).filter(|&i| all.contains(&basin[i]) && h[i] > 0.0) {
            let Ok(k) = mouths.binary_search(&basin[i]) else { continue };
            let (land, area) = (&mut lands[k], w.mesh.areas[i] * radius_km * radius_km);
            *land = (land.0 + area, land.1 + area * w.climate.temperature_c[i], land.2.max(h[i]));
        }
        mouths.iter().zip(lands).map(|(&i, (area_km2, heat, top_m))| {
            let flow_km3 = w.hydro.discharge_m3s[i as usize] * 0.031_557_6; // per year
            let temp = heat / area_km2;
            (receiver[i as usize] as usize, 0.02 * flow_km3.powf(0.31) * area_km2.sqrt() * (top_m / 1000.0) * temp.max(2.0))
        })
    });
    let mut out = vec![0.0f32; n];
    brought.collect::<Vec<_>>().into_iter().for_each(|(sea, mud)| out[sea] += mud);
    out
}

/// Concentration (mg/l) once currents, eddies & settling balance what rivers bring.
fn spread_mud(w: &Inputs, source_kg_s: &[f32]) -> Vec<f32> {
    let n = w.mesh.cell_count();
    let h = &w.elevation.elevation_m;
    let radius_m = w.params.planet.radius_km * 1000.0;
    // At each sweep mud goes one cell further: these cells come by the number of sweeps that it takes to get there.
    const AWAY: u32 = u32::MAX;
    let place: Vec<AtomicU32> = (0..n).into_par_iter().map(|_| AtomicU32::new(AWAY)).collect();
    let reach = |i: &u32| h[*i as usize] <= 0.0 && place[*i as usize].load(Relaxed) == AWAY && place[*i as usize].swap(0, Relaxed) == AWAY;
    let mut muddy: Vec<u32> = (0..n as u32).into_par_iter().filter(|&i| source_kg_s[i as usize] > 0.0).filter(reach).collect();
    let mut reached = vec![0, muddy.len()];
    for sweep in 1..PLUME_SWEEPS {
        let next: Vec<u32> = muddy[reached[sweep - 1]..].par_iter().flat_map_iter(|&i| w.mesh.neighbors_of(i as usize)).copied().filter(reach).collect();
        muddy.extend(next);
        reached.push(muddy.len());
    }
    muddy.par_iter().enumerate().for_each(|(k, &i)| place[i as usize].store(k as u32, Relaxed));
    // Water exchanged with each neighbor (m3/s): what flows in from which of these cells, and the total that leaves
    let rows: Vec<([(u32, f32); 6], f32)> = muddy
        .par_iter()
        .map(|&i| {
            let i = i as usize;
            let p = w.mesh.positions[i];
            let area = w.mesh.areas[i] * radius_m * radius_m;
            let (mut inflow, mut leaving) = ([(0, 0.0); 6], SETTLING * area);
            for (row, &j) in inflow.iter_mut().zip(w.mesh.neighbors_of(i).iter().filter(|&&j| h[j as usize] <= 0.0)) {
                let away = w.mesh.positions[j as usize] - p;
                let dist = away.length();
                // Hexagons: each side is 1 / sqrt(3) of the distance between centers.
                let door_m2 = dist * radius_m * 0.577 * PLUME_DEPTH_M;
                let current = (w.ocean.current[i] + w.ocean.current[j as usize]) * 0.5;
                let out = current.dot(away) / dist * door_m2;
                let mix = PLUME_MIXING / (dist * radius_m) * door_m2;
                leaving += out.max(0.0) + mix;
                let from = place[j as usize].load(Relaxed);
                if from != AWAY {
                    *row = (from, (-out).max(0.0) + mix);
                }
            }
            (inflow, leaving)
        })
        .collect();
    let (mut mud, mut next) = (vec![0.0f32; muddy.len()], vec![0.0f32; muddy.len()]);
    for &count in &reached[1..] {
        next[..count].par_iter_mut().zip(&rows).zip(&muddy).for_each(|((next, (inflow, leaving)), &i)| {
            let brought: f32 = inflow.iter().map(|&(j, q)| q * mud[j as usize]).sum();
            // kg/m3 to mg/l
            *next = (brought + source_kg_s[i as usize] * 1000.0) / leaving;
        });
        std::mem::swap(&mut mud, &mut next);
    }
    place.into_par_iter().map(|k| match k.into_inner() { AWAY => 0.0, k => mud[k as usize] }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WorldPipeline, WorldSnapshot};
    use world_core::{Koppen, Permafrost};

    fn world(edit: impl Fn(&mut WorldParams)) -> WorldSnapshot {
        let mut p = WorldParams::default();
        p.mesh.subdivision = 6;
        edit(&mut p);
        WorldPipeline::new().generate(p)
    }

    fn land(w: &WorldSnapshot) -> Vec<usize> {
        (0..w.mesh.cell_count()).filter(|&i| w.elevation.elevation_m[i] > 0.0).collect()
    }

    #[test]
    fn surface_layers_follow_the_climate() {
        let w = world(|_| {});
        let s = &w.surface;
        let lat = |i: usize| w.mesh.lats[i].abs().to_degrees();
        let land = land(&w);

        // Every main climate exists, and snow comes down towards the poles.
        for main in ["A", "B", "C", "D", "E"] {
            assert!(land.iter().any(|&i| format!("{:?}", s.cells[i].koppen).starts_with(main)), "No {main} climate");
        }
        let mean_line = |from: f32, to: f32| {
            let v: Vec<f32> = land.iter().filter(|&&i| (from..to).contains(&lat(i))).map(|&i| s.snowline_m[i]).collect();
            v.iter().sum::<f32>() / v.len() as f32
        };
        let lines = [mean_line(0.0, 25.0), mean_line(35.0, 50.0), mean_line(70.0, 90.0)];
        // Little snow falls in the heart of continents, so its line stays high there at mid latitudes.
        assert!(lines[0] > lines[1] + 250.0 && lines[1] > lines[2] + 1000.0, "{lines:?}");

        for &i in &land {
            let c = &s.cells[i];
            assert!(c.trees >= 0.0 && c.grass >= 0.0 && c.trees + c.grass <= 1.0);
            // The line & the cover are two readings of the same balance.
            let above = w.elevation.elevation_m[i] - s.snowline_m[i];
            assert!(above.abs() < 1.0 || c.permanent_snow == (above > 0.0) || s.snowline_m[i] == 0.0, "{above} m, {c:?}");
            if matches!(c.koppen, Koppen::Af | Koppen::Am | Koppen::Aw) {
                assert_eq!(c.permafrost, Permafrost::None);
            }
        }

        // Reefs live in the sea, near the tropics.
        let reefs: Vec<usize> = (0..s.reef.len()).filter(|&i| s.reef[i] > 0.5).collect();
        assert!(reefs.len() > 100);
        assert!(reefs.iter().all(|&i| w.elevation.elevation_m[i] <= 0.0 && lat(i) < 45.0));
        // Some rivers cloud the sea at their mouth, and mud never reaches the open ocean.
        let mud = &s.sediment_mg_l;
        assert!(mud.iter().all(|m| m.is_finite() && *m >= 0.0) && mud.iter().any(|&m| m > 1.0));
    }

    #[test]
    fn mud_spreads_as_if_followed_everywhere() {
        let snapshot = world(|_| {});
        let w = Inputs {
            mesh: &snapshot.mesh, params: &snapshot.params, tectonics: &snapshot.tectonics, elevation: &snapshot.elevation,
            climate: &snapshot.annual_climate, hydro: &snapshot.hydro, rivers: &snapshot.rivers, lakes: &snapshot.lakes, ocean: &snapshot.ocean,
        };
        let (h, n, radius_km) = (&w.elevation.elevation_m, w.mesh.cell_count(), w.params.planet.radius_km);
        let (mut area_km2, mut heat, mut top_m) = (vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]);
        for i in (0..n).filter(|&i| h[i] > 0.0) {
            let (mouth, area) = (w.rivers.basin[i] as usize, w.mesh.areas[i] * radius_km * radius_km);
            area_km2[mouth] += area;
            heat[mouth] += area * w.climate.temperature_c[i];
            top_m[mouth] = top_m[mouth].max(h[i]);
        }
        let mut source = vec![0.0f32; n];
        for i in (0..n).filter(|&i| area_km2[i] > 0.0 && h[w.rivers.receiver[i] as usize] <= 0.0) {
            let flow_km3 = w.hydro.discharge_m3s[i] * 0.031_557_6;
            let temp = heat[i] / area_km2[i];
            source[w.rivers.receiver[i] as usize] += 0.02 * flow_km3.powf(0.31) * area_km2[i].sqrt() * (top_m[i] / 1000.0) * temp.max(2.0);
        }
        assert!(river_mud_kg_s(&w) == source);

        let radius_m = radius_km * 1000.0;
        let mut mud = vec![0.0f32; n];
        for _ in 0..PLUME_SWEEPS {
            mud = (0..n).map(|i| {
                if h[i] > 0.0 {
                    return 0.0;
                }
                let (mut brought, mut leaving) = (0.0f32, SETTLING * (w.mesh.areas[i] * radius_m * radius_m));
                for &j in w.mesh.neighbors_of(i).iter().filter(|&&j| h[j as usize] <= 0.0) {
                    let j = j as usize;
                    let away = w.mesh.positions[j] - w.mesh.positions[i];
                    let dist = away.length();
                    let door_m2 = dist * radius_m * 0.577 * PLUME_DEPTH_M;
                    let out = ((w.ocean.current[i] + w.ocean.current[j]) * 0.5).dot(away) / dist * door_m2;
                    let mix = PLUME_MIXING / (dist * radius_m) * door_m2;
                    leaving += out.max(0.0) + mix;
                    brought += ((-out).max(0.0) + mix) * mud[j];
                }
                (brought + source[i] * 1000.0) / leaving
            }).collect();
        }
        assert!(spread_mud(&w, &source) == mud && mud == snapshot.surface.sediment_mg_l);
    }

    #[test]
    fn cold_lands_are_dry_but_not_rainless() {
        let w = world(|_| {});
        let rain = |from: f32, to: f32| {
            let v: Vec<f32> = land(&w)
                .into_iter()
                .filter(|&i| (from..to).contains(&w.mesh.lats[i].abs().to_degrees()))
                .map(|i| world_core::state::precipitation_mm(w.annual_climate.moisture[i]))
                .collect();
            v.iter().sum::<f32>() / v.len() as f32
        };
        let (tropics, subpolar, polar) = (rain(0.0, 20.0), rain(55.0, 70.0), rain(75.0, 90.0));
        assert!((150.0..700.0).contains(&subpolar), "{subpolar} mm");
        assert!((30.0..250.0).contains(&polar), "{polar} mm");
        assert!(polar < subpolar && subpolar < tropics);
    }

    #[test]
    fn warmer_worlds_have_less_frozen_ground_and_snow() {
        let frozen = |offset: f32| {
            let w = world(|p| p.climate.temp_offset_c = offset);
            let land = land(&w);
            let share = |f: &dyn Fn(usize) -> bool| land.iter().filter(|&&i| f(i)).count() as f32 / land.len() as f32;
            (
                share(&|i| w.surface.cells[i].permafrost != Permafrost::None),
                share(&|i| w.surface.cells[i].permanent_snow),
            )
        };
        let (cold, warm) = (frozen(-6.0), frozen(6.0));
        assert!(cold.0 > warm.0 && cold.1 > warm.1, "{cold:?} vs {warm:?}");
    }

    #[test]
    fn a_planet_without_tilt_has_no_dry_season() {
        let w = world(|p| p.planet.axial_tilt_deg = 0.0);
        for i in land(&w) {
            let c = &w.annual_climate.cycle[i];
            assert!(c.warmth_c.iter().all(|d| d.abs() < 1e-3) && c.rain.iter().all(|r| (r - 1.0 / 12.0).abs() < 1e-4));
        }
    }
}
