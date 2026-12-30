//! Vertical cuts through the ground: a column under one point, a slice along a line, and the outer
//! shell of the whole planet.

use crate::lod::{ground_line, inspect};
use crate::strata::Exposure;
use crate::terrain::Terrain;
use rayon::prelude::*;
use world_core::rock::deep_rock;
use world_core::{Rock, Suite};
use world_sim::WorldSnapshot;

/// What lies under a point.
#[derive(Clone, Copy, Debug)]
pub struct Under {
    /// Altitude of the ground (m).
    pub elevation_m: f32,
    pub rock: Exposure,
    /// Loose sediment over the beds (m).
    pub cover_m: f32,
    pub crust_km: f32,
    pub continental: bool,
}

impl Under {
    /// Rock at a depth below the ground (m).
    pub fn at(&self, depth_m: f32, radius_km: f32) -> Rock {
        if let Some(cover) = self.rock.cover {
            if depth_m < self.cover_m {
                return cover;
            }
        }
        // Heat & pressure have turned the lowest beds into the basement.
        if depth_m / 1000.0 < 0.3 * self.crust_km.max(2.0) {
            if let Some(rock) = self.rock.bed_below(depth_m) {
                return rock;
            }
        }
        // Within the crust, limits ignore the hills & valleys carved above them.
        let level_km = (depth_m + self.rock.depth_m.clamp(-3000.0, 3000.0)) / 1000.0;
        let depth_km = if depth_m / 1000.0 < self.crust_km { level_km.clamp(0.0, 0.999 * self.crust_km) } else { depth_m / 1000.0 };
        deep_rock(depth_km, self.crust_km, self.continental, radius_km)
    }

    /// Thickness of the loose or fresh deposits on top (m).
    pub fn cover_thickness(cover: Option<Rock>, sediment_m: f32) -> f32 {
        match cover {
            Some(Rock::Alluvium) => (10.0 + 0.5 * sediment_m).min(600.0),
            Some(Rock::Sand) => 70.0,
            Some(Rock::Till) => 25.0,
            Some(Rock::RockSalt) => 40.0,
            Some(Rock::Reef) => 900.0,
            Some(_) => 35.0,
            None => 0.0,
        }
    }

    /// Layers from the ground down to `bottom_m`: rock, top & bottom (m of depth).
    pub fn layers(&self, bottom_m: f32, radius_km: f32) -> Vec<(Rock, f32, f32)> {
        let mut out: Vec<(Rock, f32, f32)> = Vec::new();
        let mut depth = 0.0f32;
        while depth < bottom_m {
            // Beds are a few meters thick near the ground, shells hundreds of km thick below.
            let step = if depth < 7000.0 { 4.0 } else { 0.004 * depth };
            let rock = self.at(depth + 0.5 * step, radius_km);
            let next = (depth + step).min(bottom_m);
            match out.last_mut() {
                Some(last) if last.0 == rock => last.2 = next,
                _ => out.push((rock, depth, next)),
            }
            depth = next;
        }
        out
    }
}

pub fn under(world: &WorldSnapshot, terrain: &Terrain, dir: [f64; 3]) -> Under {
    let here = inspect(world, terrain, dir);
    let mix = |v: &[f32]| here.weights.iter().map(|&(i, w)| v[i] * w).sum::<f32>();
    Under {
        elevation_m: here.elevation_m,
        rock: here.rock,
        cover_m: Under::cover_thickness(here.rock.cover, mix(&world.traces.sediment_m)),
        crust_km: mix(&world.tectonics.crust_thickness_km),
        continental: here.rock.suite != Suite::OceanFloor && world.tectonics.is_continental[here.nearest_cell],
    }
}

/// Slice along the great circle that leaves `dir` towards `toward` (unit vectors), centered on `dir`.
pub struct Slice {
    pub columns: Vec<Under>,
    pub top_m: f32,
    pub bottom_m: f32,
    /// Rock of each point, row by row from the top; 255 for air and 254 for water.
    pub rocks: Vec<u8>,
}

pub const AIR: u8 = 255;
pub const WATER: u8 = 254;

#[allow(clippy::too_many_arguments)]
pub fn slice(world: &WorldSnapshot, terrain: &Terrain, dir: [f64; 3], toward: [f64; 3], length_km: f64, depth_km: Option<f32>, width: usize, rows: usize) -> Slice {
    let radius_km = world.params.planet.radius_km;
    let dirs: Vec<[f64; 3]> = (0..width)
        .map(|k| {
            let a = (k as f64 / (width - 1) as f64 - 0.5) * length_km / f64::from(radius_km);
            [0, 1, 2].map(|i| dir[i] * a.cos() + toward[i] * a.sin())
        })
        .collect();
    let columns = ground_line(world, terrain, &dirs, (length_km * 1000.0) as f32 / (width - 1) as f32);
    let high = columns.iter().map(|c| c.elevation_m.max(0.0)).fold(0.0f32, f32::max);
    let low = columns.iter().map(|c| c.elevation_m).fold(f32::MAX, f32::min);
    let relief = (high - low.min(0.0)).max(60.0);
    let top_m = high + 0.12 * relief;
    let bottom_m = match depth_km {
        Some(d) => low.min(0.0) - d * 1000.0,
        None => low - (1.6 * relief).max(400.0),
    };
    let mut rocks = vec![AIR; width * rows];
    rocks.par_chunks_exact_mut(width).enumerate().for_each(|(j, row)| {
        let alt = top_m + (bottom_m - top_m) * (j as f32 + 0.5) / rows as f32;
        for (out, c) in row.iter_mut().zip(&columns) {
            *out = if alt <= c.elevation_m {
                c.at(c.elevation_m - alt, radius_km) as u8
            } else if alt <= 0.0 && c.elevation_m <= 0.0 {
                WATER
            } else {
                AIR
            };
        }
    });
    Slice { columns, top_m, bottom_m, rocks }
}

/// Depth shown by [`shell`] (km): the crust & the top of the mantle.
pub const SHELL_KM: f32 = 90.0;

/// Half a circle from pole to pole along the meridian `lon`: columns, and RGB colors of the rocks by
/// rows of depth `SHELL_KM * t^2`, which leaves room for the beds of the surface.
pub fn shell(world: &WorldSnapshot, terrain: &Terrain, lon: f64, width: usize, rows: usize) -> (Vec<Under>, Vec<u8>) {
    let radius_km = world.params.planet.radius_km;
    let dirs: Vec<[f64; 3]> = (0..width)
        .map(|k| {
            // Just short of the poles
            let lat = ((k as f64 + 0.5) / width as f64 - 0.5) * std::f64::consts::PI;
            [lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin()]
        })
        .collect();
    let columns = ground_line(world, terrain, &dirs, std::f32::consts::PI * radius_km * 1000.0 / width as f32);
    let mut rgb = Vec::with_capacity(width * rows * 3);
    for j in 0..rows {
        let t = (j as f32 + 0.5) / rows as f32;
        for c in &columns {
            rgb.extend_from_slice(&c.at(SHELL_KM * 1000.0 * t * t, radius_km).info().color);
        }
    }
    (columns, rgb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_core::WorldParams;
    use world_sim::WorldPipeline;

    #[test]
    fn crust_lies_over_the_mantle_and_the_core() {
        let mut p = WorldParams::default();
        p.mesh.subdivision = 5;
        let w = WorldPipeline::new().generate(p);
        let t = Terrain::new(&w);
        let at = |i: usize| {
            let d = w.mesh.positions[i];
            under(&w, &t, [d.x, d.y, d.z].map(f64::from))
        };
        let h = &w.elevation.elevation_m;
        let land = (0..h.len()).find(|&i| h[i] > 600.0 && w.tectonics.is_continental[i]).unwrap();
        let sea = (0..h.len()).find(|&i| h[i] < -4000.0 && !w.tectonics.is_continental[i]).unwrap();
        for i in [land, sea] {
            let u = at(i);
            let layers = u.layers(6_371_000.0, 6371.0);
            assert!(layers.windows(2).all(|p| p[0].2 == p[1].1 && p[0].0 != p[1].0));
            assert_eq!(layers.last().unwrap().0, Rock::InnerCore);
            let moho = layers.iter().find(|l| l.0 == Rock::Peridotite && l.2 > 100_000.0).unwrap();
            assert!((moho.1 / 1000.0 - u.crust_km).abs() < 0.5, "Moho at {} km, crust of {} km", moho.1 / 1000.0, u.crust_km);
            // What the cut shows at the surface is what the map shows.
            if u.rock.cover.is_none() {
                assert_eq!(layers[0].0, u.rock.bedrock());
            }
        }
        assert!(at(land).crust_km > 2.0 * at(sea).crust_km);
    }
}
