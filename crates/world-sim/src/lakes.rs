//! Lakes from the water balance of the hollows of the relief.
//!
//! A hollow receives the runoff of its whole catchment and loses water by evaporation. When the
//! inflow is larger, the lake fills up to its sill and overflows into a river. Otherwise it stays
//! closed: rivers end there and the lake only covers what evaporation can balance (salt lakes).

use crate::erosion::{
    evaporation_capacity_mm, land_evaporation_mm, route_drainage, runoff, Drainage,
};
use crate::refine::BROAD_RAD;
use world_core::math::{smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::state::precipitation_mm;
use world_core::{ClimateState, SphereMesh};

/// Hollows shallower than this are swamps rather than lakes (m).
const MIN_DEPTH_M: f32 = 2.0;
/// Rivers saw through the sill of small hollows, or fill them: a lake needs either several cells
/// or a deep basin, dug by a glacier or sunk by faults (m).
const LONE_DEPTH_M: f32 = 55.0;
/// A lone cell this much deeper than that is all under water; shallower ones only hold a smaller lake (m).
const LONE_RANGE_M: f32 = 150.0;
/// Lakes colder than this lie buried under an ice sheet.
pub const ICE_SHEET_C: f32 = -9.0;
/// Smaller lakes, as a share of a mesh cell, are left dry.
const MIN_COVER: f32 = 0.04;
/// Safety bound on re-routing passes; two or three are enough in practice.
const MAX_PASSES: usize = 12;
const NO_LAKE: u32 = u32::MAX;

/// Closed lakes were this many times better fed in wetter ages; the bed they left is salt.
const WET_AGE_INFLOW: f32 = 2.5;
/// Salt only builds up under little rain (mm per year).
const SALT_MAX_RAIN_MM: f32 = 550.0;

/// Height of a salt desert above its lowest point (m).
const SALT_RISE_M: f32 = 35.0;

/// Depth of a hollow of a single cell whose lake covers `share` of it (m).
pub fn lone_hollow_m(share: f32) -> f32 {
    LONE_DEPTH_M + 1.0 + LONE_RANGE_M * share.clamp(MIN_COVER, 1.0)
}

/// Share of a flooded cell that is under water, from its depth below the sill of a hollow of `cells`.
fn open_cover(mesh: &SphereMesh, depth_m: f32, cells: usize) -> f32 {
    if cells == 1 {
        ((depth_m - LONE_DEPTH_M) / LONE_RANGE_M).clamp(MIN_COVER, 1.0)
    } else if mesh.avg_edge_rad < BROAD_RAD {
        // Few islands stand in a cell of ~10 km.
        (depth_m / 8.0).clamp(0.75, 1.0)
    } else {
        (depth_m / 25.0).clamp(0.30, 1.0)
    }
}

/// Water lost by a lake surface over the year, in m, beyond what dry land there would lose.
fn evaporation(climate: &ClimateState, i: usize) -> f32 {
    let t = climate.temperature_c[i];
    let land = land_evaporation_mm(precipitation_mm(climate.moisture[i]), t);
    (evaporation_capacity_mm(t) - land).max(20.0) / 1000.0
}

#[derive(Clone, Copy, Debug)]
pub struct Lake {
    pub level_m: f32,
    /// Level at which it is drawn: among mountains, that of the valley floors around, which lie
    /// well below the mean altitude of the cells (see `rivers::grade_beds`).
    pub surface_m: f32,
    /// Closed lakes have no outflow and turn salty.
    pub closed: bool,
}

/// One point of the map seen by the renderer.
#[derive(Clone, Copy, Debug)]
pub struct LakeSample {
    pub water: bool,
    /// Rises from 0 around the lake to 1 at the waterline.
    pub shore: f32,
    pub level_m: f32,
    pub closed: bool,
    /// 0 at the waterline, 1 far from the shores.
    pub depth: f32,
}

#[derive(Clone, Debug)]
pub struct LakeMap {
    pub lakes: Vec<Lake>,
    /// Lake of each cell, if any.
    lake_of: Vec<u32>,
    /// Share of each cell under water.
    pub cover: Vec<f32>,
    /// Share of each cell covered by the salt of a vanished lake.
    pub salt: Vec<f32>,
    /// True on lake cells and their neighbors.
    near: Vec<bool>,
    cell_rad: f32,
}

/// Rivers and lakes of a relief under a given annual climate.
pub struct WaterBalance {
    /// Paths to the sea or to a closed lake, whose bottom cell is its own receiver.
    pub drainage: Drainage,
    /// Water leaving each land cell, in steradians of catchment x m of runoff per year.
    pub discharge: Vec<f32>,
    pub lakes: LakeMap,
}

/// A hollow filled to its sill, before knowing whether water suffices.
struct Hollow {
    outlet: usize,
    bottom: usize,
    cells: Vec<u32>,
    loss: f32,
}

pub fn balance_water(mesh: &SphereMesh, h: &[f32], climate: &ClimateState) -> WaterBalance {
    let n = h.len();
    let loss = |i: usize| mesh.areas[i] * evaporation(climate, i);
    let mut sinks: Vec<u32> = Vec::new();
    // What each sink loses once full, and hollows that were closed until more water came.
    let mut holds: Vec<f32> = Vec::new();
    let mut open = vec![false; n];
    let mut pass = 0;
    loop {
        pass += 1;
        crate::stop::check();
        let net = route_drainage(mesh, h, &sinks);

        // Group flooded cells by hollow; receivers come first, so the outlet opens each group.
        let mut hollow_of = vec![NO_LAKE; n];
        let mut hollows: Vec<Hollow> = Vec::new();
        for &c in &net.order {
            let i = c as usize;
            if net.filled[i] - h[i] <= MIN_DEPTH_M {
                continue;
            }
            let r = net.receiver[i] as usize;
            let same = hollow_of[r] != NO_LAKE && net.filled[i] - net.filled[r] < 0.5;
            let id = if same { hollow_of[r] } else { hollows.len() as u32 };
            if !same {
                hollows.push(Hollow { outlet: i, bottom: i, cells: Vec::new(), loss: 0.0 });
            }
            hollow_of[i] = id;
            let hollow = &mut hollows[id as usize];
            hollow.cells.push(c);
            hollow.loss += loss(i);
            if h[i] < h[hollow.bottom] {
                hollow.bottom = i;
            }
        }

        let lasting: Vec<bool> = hollows
            .iter()
            .map(|b| {
                let depth = net.filled[b.outlet] - h[b.bottom];
                depth > LONE_DEPTH_M || (b.cells.len() > 1 && depth > 0.25 * LONE_DEPTH_M)
            })
            .collect();
        for k in &mut hollow_of {
            if *k != NO_LAKE && !lasting[*k as usize] {
                *k = NO_LAKE;
            }
        }

        for hollow in hollows.iter_mut().filter(|b| b.cells.len() == 1) {
            hollow.loss *= open_cover(mesh, net.filled[hollow.bottom] - h[hollow.bottom], 1);
        }

        // Carry water downstream; a hollow settles its balance at its outlet, reached last.
        let mut discharge = vec![0.0f32; n];
        for &c in &net.order {
            discharge[c as usize] = mesh.areas[c as usize] * runoff(climate.moisture[c as usize], climate.temperature_c[c as usize]);
        }
        let mut new_sinks = Vec::new();
        for &c in net.order.iter().rev() {
            let i = c as usize;
            if hollow_of[i] != NO_LAKE {
                let hollow = &hollows[hollow_of[i] as usize];
                if hollow.outlet == i {
                    if discharge[i] < hollow.loss && !open[hollow.bottom] {
                        new_sinks.push((hollow.bottom as u32, hollow.loss));
                    }
                    discharge[i] = (discharge[i] - hollow.loss).max(0.0);
                }
            }
            let r = net.receiver[i] as usize;
            if r != i && h[r] > 0.0 {
                discharge[r] += discharge[i];
            }
        }
        // Rivers that used to flow elsewhere may end in a sink. With more water than it can lose, it overflows:
        // otherwise its lake would rise past its sill and drown the plains around.
        let fed: Vec<u32> = sinks.iter().zip(&holds).filter(|(&s, &hold)| discharge[s as usize] > hold).map(|(&s, _)| s).collect();
        if !(new_sinks.is_empty() && fed.is_empty()) && pass < MAX_PASSES {
            for &s in &fed {
                open[s as usize] = true;
            }
            // The others never overflow: their bottom ends the rivers around them.
            (sinks, holds) = sinks.into_iter().zip(holds).filter(|&(s, _)| !open[s as usize]).chain(new_sinks).unzip();
            continue;
        }

        let mut map = LakeMap {
            lakes: Vec::new(),
            lake_of: vec![NO_LAKE; n],
            cover: vec![0.0; n],
            salt: vec![0.0; n],
            near: vec![false; n],
            cell_rad: mesh.avg_edge_rad,
        };
        for hollow in hollows.iter().zip(&lasting).filter(|(_, &lasts)| lasts).map(|(b, _)| b) {
            let lake = Lake { level_m: net.filled[hollow.outlet], surface_m: net.filled[hollow.outlet], closed: false };
            let id = map.lakes.len() as u32;
            map.lakes.push(lake);
            for &c in &hollow.cells {
                let i = c as usize;
                map.lake_of[i] = id;
                map.cover[i] = open_cover(mesh, lake.level_m - h[i], hollow.cells.len());
            }
        }
        fill_closed_lakes(&net, h, &sinks, &discharge, loss, &mut map);
        spread_salt(&net, h, &sinks, &discharge, loss, climate, &mut map);
        for i in 0..n {
            if map.lake_of[i] != NO_LAKE {
                map.near[i] = true;
                for &nb in mesh.neighbors_of(i) {
                    map.near[nb as usize] = true;
                }
            }
        }
        return WaterBalance { drainage: net, discharge, lakes: map };
    }
}

/// Floods each closed basin from its bottom until evaporation balances the inflow.
fn fill_closed_lakes(
    net: &Drainage,
    h: &[f32],
    sinks: &[u32],
    discharge: &[f32],
    loss: impl Fn(usize) -> f32,
    map: &mut LakeMap,
) {
    let mut water: Vec<f32> = sinks.iter().map(|&s| discharge[s as usize]).collect();
    let mut basin = vec![NO_LAKE; h.len()];
    let mut lake_id = vec![NO_LAKE; sinks.len()];
    for (k, &s) in sinks.iter().enumerate() {
        basin[s as usize] = k as u32;
    }
    // Cells come by increasing height within a basin.
    for &c in &net.order {
        let i = c as usize;
        if basin[i] == NO_LAKE {
            basin[i] = basin[net.receiver[i] as usize];
        }
        let k = basin[i];
        if k == NO_LAKE || water[k as usize] <= 0.0 {
            continue;
        }
        let k = k as usize;
        let cover = (water[k] / loss(i)).min(1.0);
        water[k] = if cover < 1.0 { 0.0 } else { water[k] - loss(i) };
        if map.lake_of[i] != NO_LAKE {
            // Reached a higher lake that spills into this one.
            water[k] = 0.0;
            continue;
        }
        if cover < MIN_COVER {
            continue;
        }
        if lake_id[k] == NO_LAKE {
            lake_id[k] = map.lakes.len() as u32;
            map.lakes.push(Lake { level_m: h[i], surface_m: h[i], closed: true });
        }
        // Dips smaller than a lake of their own come after their sill, so the level never goes down.
        let level = &mut map.lakes[lake_id[k] as usize].level_m;
        *level = level.max(h[i] + 1.0);
        map.lake_of[i] = lake_id[k];
        map.cover[i] = cover;
    }
}

/// Floods closed basins as in wetter ages: what lies outside the present lake is a salt desert.
fn spread_salt(
    net: &Drainage,
    h: &[f32],
    sinks: &[u32],
    discharge: &[f32],
    loss: impl Fn(usize) -> f32,
    climate: &ClimateState,
    map: &mut LakeMap,
) {
    // Half a cell at least: water always gathers at the lowest point.
    let mut water: Vec<f32> = sinks
        .iter()
        .map(|&s| (WET_AGE_INFLOW * discharge[s as usize]).max(0.5 * loss(s as usize)))
        .collect();
    let mut basin = vec![NO_LAKE; map.salt.len()];
    for (k, &s) in sinks.iter().enumerate() {
        basin[s as usize] = k as u32;
    }
    for &c in &net.order {
        let i = c as usize;
        if basin[i] == NO_LAKE {
            basin[i] = basin[net.receiver[i] as usize];
        }
        let k = basin[i] as usize;
        if k >= water.len() || water[k] <= 0.0 {
            continue;
        }
        let flooded = (water[k] / loss(i)).min(1.0);
        water[k] = if flooded < 1.0 { 0.0 } else { water[k] - loss(i) };
        // It settles at the bottom, where fine cells tell it from the slopes around.
        if map.cell_rad < BROAD_RAD && h[i] > h[sinks[k] as usize] + SALT_RISE_M {
            continue;
        }
        let fresh = map.lake_at(i).is_some_and(|l| !l.closed);
        let dry = 1.0 - smoothstep(0.7, 1.0, precipitation_mm(climate.moisture[i]) / SALT_MAX_RAIN_MM);
        // Frozen ground hides its salt under snow & moss.
        let mild = smoothstep(3.0, 9.0, climate.temperature_c[i]);
        if !fresh {
            map.salt[i] = flooded * dry * mild;
        }
    }
}

impl LakeMap {
    /// Salt crust at `dir` in `[0, 1]`, with ragged edges. Arguments as in `sample`.
    pub fn salt_at(&self, mesh: &SphereMesh, noise: &Noise3D, dir: Vec3, nearest: usize, nyquist: f32) -> f32 {
        // The triangle around `dir` joins the nearest cell and two of its neighbors.
        let dry = |i: usize| self.salt[i] <= 0.0;
        if dry(nearest) && mesh.neighbors_of(nearest).iter().all(|&nb| dry(nb as usize)) {
            return 0.0;
        }
        let weights = mesh.smooth_weights(dir, nearest);
        let salt: f32 = weights.iter().map(|&(i, w)| self.salt[i] * w).sum();
        if salt <= 0.02 {
            return 0.0;
        }
        let edge = noise.fbm_band(dir + Vec3::new(5.2, 13.1, 1.7), 6, 1.6 / self.cell_rad, 2.1, 0.55, nyquist);
        smoothstep(0.30, 0.42, salt + 0.35 * edge)
    }

    /// Index in `lakes` of the lake of a cell.
    pub fn lake_index(&self, cell: usize) -> Option<usize> {
        let k = self.lake_of[cell] as usize;
        (k < self.lakes.len()).then_some(k)
    }

    pub fn lake_at(&self, cell: usize) -> Option<&Lake> {
        self.lakes.get(self.lake_of[cell] as usize)
    }

    /// Lake at `dir`, if one is close. `nearest` is the mesh cell closest to `dir` and `nyquist`
    /// the highest noise frequency the picture can show.
    pub fn sample(
        &self,
        mesh: &SphereMesh,
        noise: &Noise3D,
        dir: Vec3,
        nearest: usize,
        nyquist: f32,
    ) -> Option<LakeSample> {
        if !self.near[nearest] {
            return None;
        }
        // Signed field, positive under water: a full cell reaches halfway to its dry neighbors
        // and a partly covered one keeps a proportional area.
        // Shores wind around the shape known at the scale of a cell.
        let twist = |o: Vec3| noise.fbm_band(dir + o, 5, 0.75 / self.cell_rad, 2.1, 0.55, nyquist);
        let shift = Vec3::new(twist(Vec3::new(3.6, 9.1, 0.7)), twist(Vec3::new(8.2, 1.4, 5.9)), twist(Vec3::new(0.9, 6.3, 12.8)));
        // Not at the center of cells: every lake stays where it was computed.
        let off = smoothstep(0.0, 0.35, (dir - mesh.positions[nearest]).length() / self.cell_rad);
        let shifted = (dir + shift * (0.85 * self.cell_rad * off)).normalize();
        let (_, weights) = mesh.sample_weights_from(shifted, nearest);
        let (mut field, mut level, mut lake_weight) = (0.0f32, 0.0f32, 0.0f32);
        let (mut main, mut main_weight) = (NO_LAKE, 0.0f32);
        let mut others = 0.0f32;
        for (i, w) in weights {
            if self.lake_of[i] != NO_LAKE && w > main_weight {
                (main, main_weight) = (self.lake_of[i], w);
            }
        }
        for (i, w) in weights {
            if let Some(lake) = self.lake_at(i) {
                level += w * lake.surface_m;
                lake_weight += w;
            }
            field += if self.lake_of[i] == NO_LAKE {
                -w
            } else if self.lake_of[i] == main {
                let reach = 0.5 * self.cover[i].sqrt();
                w * reach / (1.0 - reach)
            } else {
                others += w;
                -1.5 * w // A strip of land parts neighboring lakes.
            };
        }
        let main = self.lakes.get(main as usize)?;
        let coast = noise.fbm_band(dir + Vec3::new(11.4, 2.8, 7.6), 6, 1.3 / self.cell_rad, 2.1, 0.55, nyquist);
        // The noise vanishes at cell centers, so that tiny lakes survive and no pond appears apart.
        // Fine cells tell the open water from the shores by themselves.
        let open = if self.cell_rad < BROAD_RAD { 1.0 - 0.7 * smoothstep(0.8, 1.0, lake_weight) } else { 1.0 };
        field += coast * open * 1.3 * (2.0 * (1.0 - main_weight)).min(1.0) * (2.0 * lake_weight).min(1.0) * (1.0 - 2.5 * others).max(0.0);
        Some(LakeSample {
            water: field > 0.0,
            shore: smoothstep(-0.45, 0.0, field),
            level_m: level / lake_weight,
            closed: main.closed,
            depth: (1.6 * field).clamp(0.0, 1.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WorldPipeline, WorldSnapshot};
    use world_core::WorldParams;

    fn world(moisture: f32) -> WorldSnapshot {
        let mut p = WorldParams::default();
        p.mesh.subdivision = 6;
        p.climate.moisture_scale = moisture;
        WorldPipeline::new().generate(p)
    }

    #[test]
    fn lakes_sit_in_hollows_and_balance_their_water() {
        let w = world(1.0);
        let h = &w.elevation.elevation_m;
        let balance = balance_water(&w.mesh, h, &w.annual_climate);
        let (net, map) = (&balance.drainage, &balance.lakes);
        assert!(!map.lakes.is_empty(), "Expected some lakes");
        assert!(balance.discharge.iter().all(|q| q.is_finite() && *q >= 0.0));

        let mut lost = vec![0.0f32; map.lakes.len()];
        for i in 0..h.len() {
            let Some(lake) = map.lake_at(i) else { continue };
            assert!(h[i] > 0.0, "Lake in the sea");
            assert!(lake.level_m >= h[i], "Lake {} below its bed {}", lake.level_m, h[i]);
            lost[map.lake_of[i] as usize] +=
                map.cover[i] * w.mesh.areas[i] * evaporation(&w.annual_climate, i);
        }
        // A closed lake evaporates at most what its rivers bring.
        for &c in &net.order {
            let i = c as usize;
            if net.receiver[i] as usize == i && map.lake_of[i] != NO_LAKE {
                let lost = lost[map.lake_of[i] as usize];
                assert!(lost <= balance.discharge[i] * 1.01, "{lost} > {}", balance.discharge[i]);
            }
        }
    }

    #[test]
    fn salt_deserts_lie_in_dry_closed_basins() {
        let mut p = WorldParams::from_preset("aride", "arrakis-9");
        p.mesh.subdivision = 6;
        let w = WorldPipeline::new().generate(p);
        let balance = balance_water(&w.mesh, &w.elevation.elevation_m, &w.annual_climate);
        let net = &balance.drainage;
        let mut salty = 0;
        for &c in &net.order {
            let mut i = c as usize;
            if balance.lakes.salt[i] < 0.3 {
                continue;
            }
            salty += 1;
            assert!(precipitation_mm(w.annual_climate.moisture[i]) < SALT_MAX_RAIN_MM);
            while net.receiver[i] as usize != i {
                i = net.receiver[i] as usize;
                assert!(w.elevation.elevation_m[i] > 0.0, "Salt in a basin open to the sea");
            }
        }
        assert!(salty > 20, "Expected salt deserts, got {salty}");
    }

    #[test]
    fn every_path_ends_in_the_sea_or_a_closed_basin() {
        let w = world(1.0);
        let h = &w.elevation.elevation_m;
        let net = balance_water(&w.mesh, h, &w.annual_climate).drainage;
        assert_eq!(net.order.len(), h.iter().filter(|&&e| e > 0.0).count());
        let mut done: Vec<bool> = h.iter().map(|&e| e <= 0.0).collect();
        for &c in &net.order {
            let r = net.receiver[c as usize];
            done[c as usize] = r == c || done[r as usize];
        }
        assert!(done.iter().all(|&ok| ok));
    }

    #[test]
    fn rain_enlarges_lakes_of_the_same_relief() {
        let w = world(1.0);
        let area = |rain: f32| {
            let mut climate = (*w.annual_climate).clone();
            climate.moisture.iter_mut().for_each(|m| *m *= rain);
            let map = balance_water(&w.mesh, &w.elevation.elevation_m, &climate).lakes;
            map.cover.iter().zip(&w.mesh.areas).map(|(c, a)| c * a).sum::<f32>()
        };
        let (dry, normal, wet) = (area(0.4), area(1.0), area(3.0));
        assert!(dry < normal && normal < wet, "Expected {dry} < {normal} < {wet}");
    }

    #[test]
    fn lakes_are_drawn_where_they_were_computed() {
        let w = world(1.0);
        let (noise, map) = (Noise3D::new(3), &w.lakes);
        let at = |i: usize| map.sample(&w.mesh, &noise, w.mesh.positions[i], i, 1e4);
        for i in 0..w.mesh.cell_count() {
            let drawn = at(i).is_some_and(|s| s.water);
            assert_eq!(drawn, map.lake_at(i).is_some(), "Cell {i}");
        }
    }

    /// Lakes left by glaciers used to be alike & evenly spaced.
    #[test]
    fn glacial_lakes_have_all_sizes_and_gather_in_districts() {
        let ranges: Vec<(f32, f32, usize)> = ["terra-001", "alpha", "beta", "gamma"].iter().map(|seed| {
            let w = WorldPipeline::new().generate(WorldParams::from_preset("terrestre", seed));
            let mut lakes = vec![(0.0f32, Vec3::ZERO, false); w.lakes.lakes.len()];
            for i in 0..w.mesh.cell_count() {
                if let Some(k) = w.lakes.lake_index(i) {
                    lakes[k].0 += w.lakes.cover[i] * w.mesh.areas[i];
                    lakes[k].1 = lakes[k].1 + w.mesh.positions[i];
                    lakes[k].2 |= w.traces.glacial[i] > 0.15;
                }
            }
            let lakes: Vec<(f32, Vec3)> = lakes.iter().filter(|l| l.2).map(|l| (l.0, l.1.normalize())).collect();
            let at = |mut v: Vec<f32>, share: f32| { v.sort_by(f32::total_cmp); v[(share * (v.len() - 1) as f32) as usize] };
            let areas = || lakes.iter().map(|l| l.0).collect();
            let gaps = || (0..lakes.len()).map(|a| (0..lakes.len()).filter(|&b| b != a).map(|b| (lakes[a].1 - lakes[b].1).length()).fold(f32::MAX, f32::min)).collect();
            (at(areas(), 0.9) / at(areas(), 0.1), at(gaps(), 0.9) / at(gaps(), 0.1), lakes.len())
        }).collect();
        for &(size, gap, count) in &ranges {
            assert!((30..160).contains(&count) && size > 6.0 && gap > 2.4, "{ranges:?}");
        }
    }
}
