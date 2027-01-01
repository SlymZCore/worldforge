//! Biomes painted on the sketch: the climate of their land becomes one that they are at home in, once relief, erosion &
//! winds are done. Rivers, lakes, soils & plants then follow by themselves.
//!
//! Biomes stay where they were painted: plates may drift, climates do not.

use rayon::prelude::*;
use std::f32::consts::TAU;
use world_core::math::{lerp, Vec3};
use world_core::noise::Noise3D;
use world_core::surface::Home;
use world_core::{Biome, ClimateState, Sketch, SphereMesh, WorldParams, WorldSeed, YearCycle, Zone};

/// Half-width of the strip where two biomes mix, and how far their limits wind, in radians (~30 & ~45 km).
const EDGE: f32 = 0.0047;
const RAGGED: f32 = 0.007;
/// Passes that average altitudes over ~200 km on cells of ~60 km.
const WIDE: usize = 16;

/// Share of each painted biome around a point, the first one being what is left to the climate. What is drawn as sea does
/// not count: coasts stray from the drawing, and what lies beyond them has the biome of the nearest drawn land.
fn shares(sketch: &Sketch, noise: &Noise3D, p: Vec3) -> [f32; 1 + Biome::PAINTED.len()] {
    let (east, north) = p.tangent_basis();
    let wind = |o: f32| noise.fbm(p + Vec3::new(o, 2.0 * o, 4.4 - o), 4, 90.0, 2.1, 0.55) * 2.2 * RAGGED;
    let p = p + east * wind(1.7) + north * wind(5.3);
    for reach in [1.0, 2.0, 4.0, 8.0, 16.0] {
        let mut found = [0.0f32; 1 + Biome::PAINTED.len()];
        for k in 0..19 {
            let (far, turn) = match k { 0 => (0.0, 0.0), 1..=6 => (0.5, k as f32 / 6.0), _ => (1.0, (k as f32 + 0.5) / 12.0) };
            let (sin, cos) = (TAU * turn).sin_cos();
            let q = (p + (east * cos + north * sin) * (far * reach * EDGE)).normalize();
            if !matches!(sketch.zone_at(q), Zone::Sea | Zone::Trench) {
                found[sketch.biome_at(q)] += 1.0;
            }
        }
        let land: f32 = found.iter().sum();
        if land > 0.0 {
            return found.map(|f| f / land);
        }
    }
    std::array::from_fn(|k| (k == 0) as u8 as f32)
}

/// Climates of the year & of the displayed season on the cells of `mesh`, whose altitudes are `h`. `wide` gives those of
/// cells of ~60 km at most.
pub fn paint(mesh: &SphereMesh, h: &[f32], wide: (&SphereMesh, &[f32]), params: &WorldParams, sketch: &Sketch, annual: &ClimateState, season: &ClimateState) -> (ClimateState, ClimateState) {
    let noise = Noise3D::new(WorldSeed::from_str(&params.seed).stage_u64("painted"));
    let lapse = params.climate.lapse_rate_c_per_km / 1000.0;
    let phase = params.atmosphere.season_phase;
    let mut broad: Vec<f32> = wide.1.iter().map(|h| h.max(0.0)).collect();
    crate::tectonics::smooth_field(wide.0, &mut broad, WIDE);

    let (mut year, mut now) = (annual.clone(), season.clone());
    const RUN: usize = 4096;
    let cells = (year.temperature_c.par_chunks_mut(RUN).zip(year.moisture.par_chunks_mut(RUN)))
        .zip(year.thermal_range_c.par_chunks_mut(RUN).zip(year.cycle.par_chunks_mut(RUN)))
        .zip(now.temperature_c.par_chunks_mut(RUN).zip(now.moisture.par_chunks_mut(RUN)));
    cells.enumerate().for_each(|(run, (((temp, moist), (range, cycle)), (temp_now, moist_now)))| {
        let mut near = wide.0.nearest_cell(mesh.positions[run * RUN]);
        for k in 0..temp.len() {
            let i = run * RUN + k;
            if h[i] <= 0.0 {
                continue;
            }
            let p = mesh.positions[i];
            let shares = shares(sketch, &noise, p);
            if shares[0] >= 1.0 {
                continue;
            }
            near = wide.0.nearest_cell_from(p, near);
            let around: f32 = wide.0.smooth_weights(p, near).iter().map(|&(c, w)| broad[c] * w).sum();
            // At home at the altitude of the country around: summits stay colder than valleys.
            let cooler_c = lapse * (h[i] - around);
            let homes: Vec<(Home, f32)> = Biome::PAINTED.iter().zip(&shares[1..]).filter(|(_, &w)| w > 0.0).filter_map(|(b, &w)| Some((b.home(p.y >= 0.0)?, w))).collect();
            let mix = |natural: f32, home: &dyn Fn(&Home) -> f32| natural * shares[0] + homes.iter().map(|(b, w)| home(b) * w).sum::<f32>();
            temp[k] = mix(temp[k], &|b| b.temp_c - cooler_c);
            moist[k] = mix(moist[k], &|b| b.moisture());
            range[k] = mix(range[k], &|b| 2.0 * swing_c(&b.cycle, 1.0).abs());
            cycle[k] = YearCycle::blend(homes.iter().map(|(b, w)| (b.cycle, *w)).chain([(cycle[k], shares[0])]));
            temp_now[k] = mix(temp_now[k], &|b| b.temp_c - cooler_c + swing_c(&b.cycle, phase));
            moist_now[k] = mix(moist_now[k], &|b| Home { rain_mm: b.rain_mm * 12.0 * at_phase(&b.cycle.rain, phase), ..*b }.moisture());
        }
    });
    (year, now)
}

/// Gap to the mean temperature of the year at a season phase.
fn swing_c(cycle: &YearCycle, phase: f32) -> f32 {
    cycle.warmth_c[5] / YearCycle::PHASES[5] * phase
}

fn at_phase(months: &[f32; 6], phase: f32) -> f32 {
    let next = YearCycle::PHASES.iter().position(|&p| p >= phase).unwrap_or(5).max(1);
    let (a, b) = (YearCycle::PHASES[next - 1], YearCycle::PHASES[next]);
    lerp(months[next - 1], months[next], ((phase - a) / (b - a)).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WorldPipeline, WorldSnapshot};
    use std::sync::Arc;

    /// A continent on each side of the equator, with a mountain chain.
    fn zone(p: Vec3) -> Zone {
        let (lat, lon) = p.to_lat_lon();
        let (lat, lon) = (lat.to_degrees(), lon.to_degrees());
        match () {
            _ if lat.abs() > 60.0 || !(-60.0..60.0).contains(&lon) => Zone::Sea,
            _ if (lon - 45.0).abs() < 2.5 && lat.abs() < 40.0 => Zone::Mountains,
            _ => Zone::Land,
        }
    }

    /// Where the climate would make none of them: a desert at the equator, a rainforest & an ice cap in the middle latitudes.
    fn biome(p: Vec3) -> Option<Biome> {
        let (lat, lon) = p.to_lat_lon();
        let (lat, lon) = (lat.to_degrees(), lon.to_degrees());
        match () {
            _ if !(-55.0..30.0).contains(&lon) => None,
            _ if lat.abs() < 12.0 => Some(Biome::SubtropicalDesert),
            _ if (30.0..50.0).contains(&lat) => Some(Biome::TropicalRainforest),
            _ if (-50.0..-30.0).contains(&lat) => Some(Biome::PolarIce),
            _ => None,
        }
    }

    fn share(w: &WorldSnapshot, wanted: Biome) -> f32 {
        let own = |i: &usize| w.elevation.elevation_m[*i] > 0.0 && biome(w.mesh.positions[*i]) == Some(wanted);
        let all: Vec<usize> = (0..w.mesh.cell_count()).filter(own).collect();
        all.iter().filter(|&&i| w.surface.cells[i].biome == wanted).count() as f32 / all.len() as f32
    }

    #[test]
    fn painted_biomes_are_there_and_leave_the_relief_alone() {
        let mut pipe = WorldPipeline::new();
        let mut params = WorldParams::default();
        params.mesh.subdivision = 6;
        params.tectonics.drift_myr = 0.0;
        let bare = Sketch::draw(1024, 512, 0.2, zone);
        params.sketch = Some(bare.clone());
        let before = pipe.generate(params.clone());
        params.sketch = Some(bare.clone().painted(biome));
        let after = pipe.generate(params.clone());

        let hit = |w: &WorldSnapshot| w.stats.stages.iter().filter(|s| s.cache_hit).count();
        assert!(Arc::ptr_eq(&after.elevation, &before.elevation) && Arc::ptr_eq(&after.tectonics, &before.tectonics) && hit(&after) >= 8, "{:?}", after.stats.stages);
        for b in [Biome::SubtropicalDesert, Biome::TropicalRainforest, Biome::PolarIce] {
            println!("{b:?}: {} of its land, {} before", share(&after, b), share(&before, b));
            assert!(share(&after, b) > 0.8 && share(&before, b) < 0.4, "{b:?}: {} of its land, {} before", share(&after, b), share(&before, b));
        }
        // Rivers dry up in the desert, but for those of the mountains beside it.
        let water = |w: &WorldSnapshot| (0..w.mesh.cell_count()).filter(|&i| biome(w.mesh.positions[i]) == Some(Biome::SubtropicalDesert)).map(|i| w.hydro.discharge_m3s[i]).sum::<f32>();
        assert!(water(&after) < 0.5 * water(&before), "{} m3/s, then {}", water(&before), water(&after));
        // Nothing changes far from any brush.
        for i in (0..before.mesh.cell_count()).filter(|&i| before.mesh.positions[i].to_lat_lon().1.to_degrees() > 35.0) {
            assert_eq!(before.annual_climate.temperature_c[i], after.annual_climate.temperature_c[i]);
        }
        // Erased, they leave the very same world.
        params.sketch = Some(bare);
        let undone = pipe.generate(params);
        assert!(undone.rivers.receiver == before.rivers.receiver && undone.surface.cells == before.surface.cells);
    }

    #[test]
    fn seasons_swing_around_the_painted_year() {
        let home = Biome::Savanna.home(true).unwrap();
        assert!((swing_c(&home.cycle, 1.0) - 3.0).abs() < 1e-3 && at_phase(&home.cycle.rain, 1.0) == 0.18 && at_phase(&home.cycle.rain, -1.0) == 0.01);
        assert!(swing_c(&Biome::Savanna.home(false).unwrap().cycle, 1.0) < 0.0);
    }
}
