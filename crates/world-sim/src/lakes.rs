//! Lakes from the water balance of the hollows of the relief.
//!
//! A hollow receives the runoff of its whole catchment and loses water by evaporation. When the
//! inflow is larger, the lake fills up to its sill and overflows into a river. Otherwise it stays
//! closed: rivers end there and the lake only covers what evaporation can balance (salt lakes).

use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::{AcqRel, Relaxed}};
use crate::erosion::{
    evaporation_capacity_mm, land_evaporation_mm, runoff, Drainage, Flood,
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
    /// By rising level, as in `Drainage::order`; none if it is no longer there.
    cells: Vec<u32>,
    loss: f32,
    /// Neither sawn through nor filled by rivers
    lasts: bool,
}

impl Drainage {
    /// Place of a cell in `order`.
    fn rank(&self, c: u32) -> u64 {
        u64::from(self.filled[c as usize].to_bits()) << 32 | u64::from(c)
    }

    /// Cells that flow into another one, in the same order as in `order`.
    #[inline]
    pub(crate) fn donors(&self, mesh: &SphereMesh, i: usize) -> impl DoubleEndedIterator<Item = usize> {
        let (mut ranks, mut count) = ([u64::MAX; 6], 0);
        for &nb in mesh.neighbors_of(i).iter().filter(|&&nb| self.receiver[nb as usize] as usize == i) {
            ranks[count] = self.rank(nb);
            count += 1;
        }
        if count > 1 {
            ranks.sort_unstable();
        }
        (0..count).map(move |k| ranks[k] as u32 as usize)
    }

    /// The cells of `order` by index, which makes neighbors lie close in memory.
    pub(crate) fn land(&self) -> Vec<u32> {
        // Without any sea, water goes nowhere.
        let sea = self.filled.par_iter().any(|&m| m <= 0.0);
        (0..self.filled.len() as u32).into_par_iter().filter(|&c| sea && self.filled[c as usize] > 0.0).collect()
    }

    /// The land cell that another one flows into, if any.
    #[inline]
    pub(crate) fn next(&self, i: usize) -> Option<usize> {
        let r = self.receiver[i] as usize;
        (r != i && self.filled[r] > 0.0).then_some(r)
    }
}

pub(crate) fn zeros<T: Default + Send>(n: usize) -> Vec<T> {
    (0..n).into_par_iter().map(|_| T::default()).collect()
}

/// What flows where, and in which hollows. Once sinks come or go, only what depends on them is worked out again.
struct Flows<'a, L> {
    mesh: &'a SphereMesh,
    h: &'a [f32],
    /// Water that each cell gives, and what it loses under a lake
    rain: Vec<f32>,
    loss: L,
    /// But for `order`
    net: Drainage,
    land: Vec<u32>,
    hollow_of: Vec<u32>,
    hollows: Vec<Hollow>,
    /// Bits of the water leaving each cell
    discharge: Vec<AtomicU32>,
    /// See `down_rivers`
    awaited: Vec<AtomicU8>,
    /// Cells where it is about to be worked out again
    stale: Vec<AtomicBool>,
}

/// Gives each of these cells its turn once all those among them that flow into it have had theirs, on all threads.
/// `awaited` counts for each cell those that are still to come: 0 before & after.
pub(crate) fn down_rivers(net: &Drainage, cells: &[u32], awaited: &[AtomicU8], turn: impl Fn(usize) + Sync) {
    let next = |c: u32| net.next(c as usize);
    cells.par_iter().filter_map(|&c| next(c)).for_each(|r| { awaited[r].fetch_add(1, Relaxed); });
    let springs: Vec<u32> = cells.par_iter().copied().filter(|&c| awaited[c as usize].load(Relaxed) == 0).collect();
    springs.into_par_iter().for_each(|mut c| loop {
        turn(c as usize);
        match next(c) {
            Some(r) if awaited[r].fetch_sub(1, AcqRel) == 1 => c = r as u32,
            _ => break,
        }
    });
}

/// Works out the value of each of these cells from that of the land cell that it flows into, if any, on all threads. The
/// others get `rest`.
pub(crate) fn up_rivers(net: &Drainage, cells: &[u32], rest: impl Fn(usize) -> u32 + Sync, value: impl Fn(usize, Option<u32>) -> u32 + Sync) -> Vec<u32> {
    const UNKNOWN: u32 = u32::MAX;
    let values: Vec<AtomicU32> = (0..net.receiver.len()).into_par_iter().map(|i| AtomicU32::new(rest(i))).collect();
    cells.par_iter().for_each(|&c| values[c as usize].store(UNKNOWN, Relaxed));
    // Several threads may come by the same cell, and then find the same.
    cells.par_iter().with_min_len(1024).for_each_init(Vec::new, |way: &mut Vec<usize>, &c| {
        let mut at = Some(c as usize);
        let mut below = None;
        while let Some(i) = at {
            let known = values[i].load(Relaxed);
            if known != UNKNOWN {
                below = Some(known);
                break;
            }
            way.push(i);
            at = net.next(i);
        }
        while let Some(i) = way.pop() {
            let found = value(i, below);
            values[i].store(found, Relaxed);
            below = Some(found);
        }
    });
    values.into_iter().map(AtomicU32::into_inner).collect()
}

/// The same for altitudes & the like.
pub(crate) fn up_rivers_f32(net: &Drainage, cells: &[u32], rest: f32, value: impl Fn(usize, Option<f32>) -> f32 + Sync) -> Vec<f32> {
    let bits = up_rivers(net, cells, |_| rest.to_bits(), |i, below| value(i, below.map(f32::from_bits)).to_bits());
    bits.into_iter().map(f32::from_bits).collect()
}

impl<'a, L: Fn(usize) -> f32 + Sync> Flows<'a, L> {
    fn new(mesh: &'a SphereMesh, h: &'a [f32], rain: Vec<f32>, loss: L, net: Drainage) -> Self {
        let n = h.len();
        let land = net.land();
        let mut out = Self {
            mesh, h, rain, loss, net,
            land: Vec::new(),
            hollow_of: vec![NO_LAKE; n],
            hollows: Vec::new(),
            discharge: zeros(n),
            awaited: zeros(n),
            stale: zeros(n),
        };
        out.group(&land);
        out.carry(&land);
        out.land = land;
        out
    }

    fn leaving(&self, i: usize) -> f32 {
        f32::from_bits(self.discharge[i].load(Relaxed))
    }

    /// Water that gathers in a cell, before any lake there takes its share.
    fn gathered(&self, i: usize) -> f32 {
        self.net.donors(self.mesh, i).rev().fold(self.rain[i], |sum, d| sum + self.leaving(d))
    }

    /// Brings hollows & flows up to date, once the ways of the water have changed in the cells `moved`.
    fn follow(&mut self, moved: &[u32]) {
        let anew = self.group(moved);
        // What flows through these cells changes all the way down.
        let claim = |i: usize| (self.h[i] > 0.0 && !self.stale[i].swap(true, Relaxed)).then_some(i as u32);
        let down = |c: u32| std::iter::successors(claim(c as usize), |&c| self.net.next(c as usize).and_then(claim));
        let stale: Vec<u32> = moved.par_iter().chain(&anew).flat_map_iter(|&c| down(c)).collect();
        self.carry(&stale);
        stale.par_iter().for_each(|&c| self.stale[c as usize].store(false, Relaxed));
    }

    /// Finds again the hollows around the cells `moved`, and gives their cells.
    fn group(&mut self, moved: &[u32]) -> Vec<u32> {
        let (net, h, hollow_of) = (&self.net, self.h, &mut self.hollow_of);
        let flooded = |c: &u32| net.filled[*c as usize] - h[*c as usize] > MIN_DEPTH_M;
        let mut anew: Vec<u32> = moved.par_iter().copied().filter(flooded).collect();
        let hollows = &mut self.hollows;
        let mut undo = |k: u32, hollow_of: &mut [u32], anew: &mut Vec<u32>| {
            if k != NO_LAKE {
                hollows[k as usize].lasts = false;
                let cells = std::mem::take(&mut hollows[k as usize].cells);
                cells.iter().for_each(|&c| hollow_of[c as usize] = NO_LAKE);
                anew.extend(cells.into_iter().filter(flooded));
            }
        };
        moved.iter().for_each(|&c| undo(hollow_of[c as usize], hollow_of, &mut anew));
        // Those that they join now
        let mut k = 0;
        while k < anew.len() {
            undo(hollow_of[net.receiver[anew[k] as usize] as usize], hollow_of, &mut anew);
            k += 1;
        }
        anew.par_sort_unstable_by_key(|&c| net.rank(c));
        anew.dedup();

        // Receivers come first, so the outlet opens each group.
        let first_new = self.hollows.len();
        for &c in &anew {
            let i = c as usize;
            let r = net.receiver[i] as usize;
            let same = hollow_of[r] != NO_LAKE && net.filled[i] - net.filled[r] < 0.5;
            let id = if same { hollow_of[r] } else { self.hollows.len() as u32 };
            if !same {
                self.hollows.push(Hollow { outlet: i, bottom: i, cells: Vec::new(), loss: 0.0, lasts: false });
            }
            hollow_of[i] = id;
            let hollow = &mut self.hollows[id as usize];
            hollow.cells.push(c);
            hollow.loss += (self.loss)(i);
            if h[i] < h[hollow.bottom] {
                hollow.bottom = i;
            }
        }
        for b in &mut self.hollows[first_new..] {
            let depth = net.filled[b.outlet] - h[b.bottom];
            b.lasts = depth > LONE_DEPTH_M || (b.cells.len() > 1 && depth > 0.25 * LONE_DEPTH_M);
            if b.cells.len() == 1 {
                b.loss *= open_cover(self.mesh, net.filled[b.bottom] - h[b.bottom], 1);
            }
        }
        anew
    }

    /// Carries water down through some cells. A hollow settles its balance at its outlet, reached last.
    fn carry(&self, cells: &[u32]) {
        down_rivers(&self.net, cells, &self.awaited, |i| {
            let mut water = self.gathered(i);
            let hollow = self.hollows.get(self.hollow_of[i] as usize);
            if let Some(b) = hollow.filter(|b| b.lasts && b.outlet == i) {
                water = (water - b.loss).max(0.0);
            }
            self.discharge[i].store(water.to_bits(), Relaxed);
        });
    }
}

pub fn balance_water(mesh: &SphereMesh, h: &[f32], climate: &ClimateState) -> WaterBalance {
    let n = h.len();
    let loss = |i: usize| mesh.areas[i] * evaporation(climate, i);
    let rain: Vec<f32> = (0..n).into_par_iter().map(|i| mesh.areas[i] * runoff(climate.moisture[i], climate.temperature_c[i])).collect();
    let mut sinks: Vec<u32> = Vec::new();
    // What each sink loses once full, and hollows that were closed until more water came.
    let mut holds: Vec<f32> = Vec::new();
    let mut open = vec![false; n];
    let flood = Flood::new(mesh, h);
    let mut flows = Flows::new(mesh, h, rain, loss, flood.ways());
    let drained = flood.copy();
    for _ in 1..MAX_PASSES {
        crate::stop::check();
        let dries = |b: &&Hollow| b.lasts && !open[b.bottom] && flows.gathered(b.outlet) < b.loss;
        let new_sinks: Vec<(u32, f32)> = flows.hollows.iter().filter(dries).map(|b| (b.bottom as u32, b.loss)).collect();
        // Rivers that used to flow elsewhere may end in a sink. With more water than it can lose, it overflows:
        // otherwise its lake would rise past its sill and drown the plains around.
        let fed: Vec<u32> = sinks.iter().zip(&holds).filter(|(&s, &hold)| flows.leaving(s as usize) > hold).map(|(&s, _)| s).collect();
        if new_sinks.is_empty() && fed.is_empty() {
            break;
        }
        for &s in &fed {
            open[s as usize] = true;
        }
        // The others never overflow: their bottom ends the rivers around them.
        (sinks, holds) = sinks.into_iter().zip(holds).filter(|&(s, _)| !open[s as usize]).chain(new_sinks).unzip();
        let moved = drained.change_sinks(&flood, &fed, &sinks, &mut flows.net);
        flows.follow(&moved);
    }
    let Flows { mut net, land, mut hollows, discharge, loss, .. } = flows;
    let discharge: Vec<f32> = discharge.into_par_iter().map(|d| f32::from_bits(d.into_inner())).collect();
    let mut ranks: Vec<u64> = land.into_par_iter().map(|c| net.rank(c)).collect();
    ranks.par_sort_unstable();
    net.order = ranks.into_par_iter().map(|rank| rank as u32).collect();

    let mut map = LakeMap {
        lakes: Vec::new(),
        lake_of: (0..n).into_par_iter().map(|_| NO_LAKE).collect(),
        cover: vec![0.0; n],
        salt: vec![0.0; n],
        near: vec![false; n],
        cell_rad: mesh.avg_edge_rad,
    };
    hollows.retain(|b| b.lasts);
    hollows.sort_unstable_by_key(|b| net.rank(b.outlet as u32));
    for hollow in &hollows {
        let lake = Lake { level_m: net.filled[hollow.outlet], surface_m: net.filled[hollow.outlet], closed: false };
        let id = map.lakes.len() as u32;
        map.lakes.push(lake);
        for &c in &hollow.cells {
            let i = c as usize;
            map.lake_of[i] = id;
            map.cover[i] = open_cover(mesh, lake.level_m - h[i], hollow.cells.len());
            map.shore(mesh, i);
        }
    }
    sinks.sort_unstable_by_key(|&s| net.rank(s));
    for &s in &sinks {
        fill_closed_lake(mesh, &net, h, s as usize, discharge[s as usize], &loss, &mut map);
        spread_salt(mesh, &net, h, s as usize, discharge[s as usize], &loss, climate, &mut map);
    }
    WaterBalance { drainage: net, discharge, lakes: map }
}

/// Visits the cells of a closed basin by rising level, from its bottom on, as long as `visit` wants more.
fn flood_basin(mesh: &SphereMesh, net: &Drainage, sink: usize, mut visit: impl FnMut(usize) -> bool) {
    let mut shore = BinaryHeap::from([Reverse(net.rank(sink as u32))]);
    while let Some(Reverse(rank)) = shore.pop() {
        let i = rank as u32 as usize;
        if !visit(i) {
            return;
        }
        shore.extend(net.donors(mesh, i).map(|d| Reverse(net.rank(d as u32))));
    }
}

/// Floods a closed basin from its bottom until evaporation balances the inflow.
fn fill_closed_lake(mesh: &SphereMesh, net: &Drainage, h: &[f32], sink: usize, mut water: f32, loss: impl Fn(usize) -> f32, map: &mut LakeMap) {
    let mut id = NO_LAKE;
    flood_basin(mesh, net, sink, |i| {
        // It may reach a higher lake that spills into this one.
        if water <= 0.0 || map.lake_of[i] != NO_LAKE {
            return false;
        }
        let cover = (water / loss(i)).min(1.0);
        water = if cover < 1.0 { 0.0 } else { water - loss(i) };
        if cover < MIN_COVER {
            return false;
        }
        if id == NO_LAKE {
            id = map.lakes.len() as u32;
            map.lakes.push(Lake { level_m: h[i], surface_m: h[i], closed: true });
        }
        // Dips smaller than a lake of their own come after their sill, so the level never goes down.
        let level = &mut map.lakes[id as usize].level_m;
        *level = level.max(h[i] + 1.0);
        map.lake_of[i] = id;
        map.cover[i] = cover;
        map.shore(mesh, i);
        true
    });
}

/// Floods a closed basin as in wetter ages: what lies outside the present lake is a salt desert.
#[allow(clippy::too_many_arguments)]
fn spread_salt(
    mesh: &SphereMesh,
    net: &Drainage,
    h: &[f32],
    sink: usize,
    inflow: f32,
    loss: impl Fn(usize) -> f32,
    climate: &ClimateState,
    map: &mut LakeMap,
) {
    // Half a cell at least: water always gathers at the lowest point.
    let mut water = (WET_AGE_INFLOW * inflow).max(0.5 * loss(sink));
    flood_basin(mesh, net, sink, |i| {
        if water <= 0.0 {
            return false;
        }
        let flooded = (water / loss(i)).min(1.0);
        water = if flooded < 1.0 { 0.0 } else { water - loss(i) };
        // It settles at the bottom, where fine cells tell it from the slopes around.
        if map.cell_rad < BROAD_RAD && h[i] > h[sink] + SALT_RISE_M {
            return true;
        }
        let fresh = map.lake_at(i).is_some_and(|l| !l.closed);
        let dry = 1.0 - smoothstep(0.7, 1.0, precipitation_mm(climate.moisture[i]) / SALT_MAX_RAIN_MM);
        // Frozen ground hides its salt under snow & moss.
        let mild = smoothstep(3.0, 9.0, climate.temperature_c[i]);
        if !fresh {
            map.salt[i] = flooded * dry * mild;
        }
        true
    });
}

impl LakeMap {
    /// Marks a cell of a lake & those around it as near one.
    fn shore(&mut self, mesh: &SphereMesh, cell: usize) {
        self.near[cell] = true;
        mesh.neighbors_of(cell).iter().for_each(|&nb| self.near[nb as usize] = true);
    }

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

    /// The plain way: each pass from nothing, one cell after the other. Gives the lasting hollows & the water of each cell.
    fn one_by_one(mesh: &SphereMesh, h: &[f32], rain: &[f32], loss: &impl Fn(usize) -> f32, net: &Drainage) -> (Vec<Vec<u32>>, Vec<f32>) {
        let (mut hollow_of, mut hollows) = (vec![usize::MAX; h.len()], Vec::<Vec<u32>>::new());
        for &c in net.order.iter().filter(|&&c| net.filled[c as usize] - h[c as usize] > MIN_DEPTH_M) {
            let (i, r) = (c as usize, net.receiver[c as usize] as usize);
            if hollow_of[r] == usize::MAX || net.filled[i] - net.filled[r] >= 0.5 {
                hollow_of[i] = hollows.len();
                hollows.push(vec![c]);
            } else {
                hollow_of[i] = hollow_of[r];
                hollows[hollow_of[r]].push(c);
            }
        }
        let depth = |cells: &[u32]| net.filled[cells[0] as usize] - cells.iter().map(|&c| h[c as usize]).fold(f32::MAX, f32::min);
        hollows.retain(|cells| depth(cells) > LONE_DEPTH_M || (cells.len() > 1 && depth(cells) > 0.25 * LONE_DEPTH_M));
        let mut water = rain.to_vec();
        for &c in net.order.iter().rev() {
            let (i, r) = (c as usize, net.receiver[c as usize] as usize);
            if let Some(cells) = hollows.iter().find(|cells| cells[0] == c) {
                let share = if cells.len() == 1 { open_cover(mesh, depth(cells), 1) } else { 1.0 };
                water[i] = (water[i] - cells.iter().map(|&c| loss(c as usize)).fold(0.0, |a, b| a + b) * share).max(0.0);
            }
            if r != i && h[r] > 0.0 {
                water[r] += water[i];
            }
        }
        (hollows, water)
    }

    #[test]
    fn water_follows_the_sinks_as_if_they_had_always_been_there() {
        let (mesh, noise) = (SphereMesh::generate(6), Noise3D::new(5));
        let h: Vec<f32> = mesh.positions.iter().map(|&p| noise.fbm(p, 6, 3.0, 2.1, 0.6) * 2500.0 + 300.0).collect();
        let rain: Vec<f32> = (0..h.len()).map(|i| if h[i] > 0.0 { 0.1 + 0.01 * (i % 13) as f32 } else { 0.0 }).collect();
        let loss = |i: usize| 0.9 + 0.1 * (i % 7) as f32;
        let flood = Flood::new(&mesh, &h);
        let mut flows = Flows::new(&mesh, &h, rain.clone(), loss, flood.ways());
        let drained = flood.copy();
        let mut sinks: Vec<u32> = Vec::new();
        for pass in 0..5 {
            let net = flood.drain(&sinks);
            let (hollows, water) = one_by_one(&mesh, &h, &rain, &loss, &net);
            assert!(flows.net.filled == net.filled && flows.net.receiver == net.receiver, "ways of pass {pass}");
            assert!((0..h.len()).all(|i| h[i] <= 0.0 || flows.leaving(i) == water[i]), "water of pass {pass}");
            let mut found: Vec<&Hollow> = flows.hollows.iter().filter(|b| b.lasts).collect();
            found.sort_by_key(|b| net.rank(b.outlet as u32));
            assert!(found.len() > 20 && found.iter().map(|b| &b.cells).eq(&hollows), "hollows of pass {pass}");

            let new: Vec<u32> = found.iter().skip(pass).step_by(3).map(|b| b.bottom as u32).collect();
            let gone: Vec<u32> = sinks.iter().copied().skip(pass).step_by(4).collect();
            sinks.retain(|s| !gone.contains(s));
            sinks.extend(new);
            let moved = drained.change_sinks(&flood, &gone, &sinks, &mut flows.net);
            flows.follow(&moved);
        }

        // Up the rivers
        let (net, mut mouth) = (flood.drain(&sinks), (0..h.len() as u32).collect::<Vec<_>>());
        for &c in net.order.iter().filter(|&&c| h[net.receiver[c as usize] as usize] > 0.0) {
            mouth[c as usize] = mouth[net.receiver[c as usize] as usize];
        }
        assert!(up_rivers(&net, &net.land(), |i| i as u32, |i, below| below.unwrap_or(i as u32)) == mouth);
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
