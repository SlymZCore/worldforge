//! Erosion of the relief by rivers, glaciers & rockfalls on the geodesic mesh.
//!
//! Rain runs downhill along a drainage network that always reaches the sea (priority-flood),
//! rivers gather it and incise the relief following the stream power law
//! `dh/dt = -K * sqrt(Q) * slope`, and part of the sediment settles in lakes, valleys & deltas.
//!
//! Glaciers of the last ice age follow the same paths: snow feeds them where it survives summer,
//! they melt lower down, scour their bed and leave hollows that become lakes. Slopes too steep to
//! hold crumble onto their neighbors, faster where water freezes & thaws.

use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed};
use std::sync::Mutex;
use crate::refine::BROAD_RAD;
use world_core::math::smoothstep;
use world_core::noise::Noise3D;
use world_core::rng::Rng64;
use world_core::state::precipitation_mm;
use crate::geology::{wear, GeologyState, Wear};
use world_core::rock::RockTables;
use world_core::{ClimateState, ElevationState, ErosionTraces, SphereMesh, WorldParams, WorldSeed};

/// Number of incision steps; rivers are re-routed between steps.
pub const STEPS: usize = 10;
/// Total incision over all steps at strength 1. Slopes & discharges are expressed in cell units,
/// so the result does not depend on planet radius and only weakly on mesh resolution.
const INCISION: f32 = 1.5;
/// Share of the local sediment load that settles on the way (Davy & Lague deposition number).
const DEPOSITION: f32 = 0.35;
/// Smallest drop (m) imposed along flow paths, so that flats & lakes drain too.
const MIN_DROP_M: f32 = 0.01;
/// Deltas never rise above this depth: erosion leaves coastlines where tectonics put them.
const DELTA_TOP_M: f32 = -30.0;

/// Ice ages are colder than the present climate by this much (deg C).
const ICE_AGE_COOLING_C: f32 = 7.0;
/// Ice melted per year for each degree above `MELT_START_C` (m).
const MELT_M_PER_C: f32 = 0.25;
const MELT_START_C: f32 = -4.0;
/// Glaciers leave their mark below the first of these yearly means (present deg C), none above the
/// second: during ice ages the ice of the Alps stopped where it is now ~10 deg C.
const MILD_C: (f32, f32) = (6.0, 10.5);
/// Glacier scouring over all steps at strength 1, as `INCISION`.
const SCOURING: f32 = 1.3;
/// Depth of the large hollows that glaciers leave (m), and how likely one is where most favorable.
const HOLLOW_M: f32 = 140.0;
const HOLLOW_ODDS: f32 = 0.45;
/// Smallest & largest of them, in cells.
const HOLLOW_SMALLEST: f32 = 0.10;
const HOLLOW_LARGEST: f32 = 14.0;
/// Basins of high mountains: lowest altitude (m), depth (m), number & least distance (radians).
const HIGHLAND_M: f32 = 1000.0;
const HIGHLAND_DEPTH_M: f32 = 130.0;
const HIGHLAND_BASINS: usize = 14;
const HIGHLAND_SPACING: f32 = 0.075;
/// Steepest regional slope that holds (m of drop per radian; ~2.5 % on Earth). A cell spans tens
/// of km, so this stands for flanks whose cliffs are far steeper.
const STABLE_SLOPE: f32 = 160_000.0;

/// How much steeper the ground is between the cells of a mesh than between those of ~60 km: the closer two places,
/// the less their altitudes differ, but not in proportion.
fn steeper(mesh: &SphereMesh) -> f32 {
    (BROAD_RAD / mesh.avg_edge_rad).max(1.0).powf(0.45)
}

/// Drainage network of the land cells (`elevation > 0`).
pub struct Drainage {
    /// Downstream neighbor of each land cell (itself for ocean cells & sinks).
    pub receiver: Vec<u32>,
    /// Land cells, every cell coming after its receiver.
    pub order: Vec<u32>,
    /// Elevation with closed depressions filled up to their spill level.
    pub filled: Vec<f32>,
}

/// Queue that gives the lowest altitude first, then the lowest cell, when none that enters lies below the last one out:
/// a radix heap, several times faster than a binary one on millions of cells.
struct Rising {
    last: u64,
    /// By the highest bit that tells a key from `last`
    buckets: [Vec<u64>; 65],
}

impl Rising {
    fn new() -> Self {
        Self { last: 0, buckets: std::array::from_fn(|_| Vec::new()) }
    }

    /// Non-negative floats sort like their bit patterns, which gives a total deterministic order.
    #[inline]
    fn push(&mut self, altitude: f32, cell: u32) {
        self.file(u64::from(altitude.to_bits()) << 32 | u64::from(cell));
    }

    #[inline]
    fn file(&mut self, key: u64) {
        debug_assert!(key >= self.last);
        self.buckets[64 - (key ^ self.last).leading_zeros() as usize].push(key);
    }

    fn pop(&mut self) -> Option<(f32, u32)> {
        if self.buckets[0].is_empty() {
            let next = self.buckets.iter().position(|b| !b.is_empty())?;
            let keys = std::mem::take(&mut self.buckets[next]);
            self.last = *keys.iter().min()?;
            keys.iter().for_each(|&k| self.file(k));
            // Its room serves again.
            self.buckets[next] = keys;
            self.buckets[next].clear();
        }
        self.buckets[0].pop().map(|k| (f32::from_bits((k >> 32) as u32), k as u32))
    }
}

/// Smallest drop to cell `j` along flow paths. Cells of ~10 km make plains so even that rivers would follow their rows:
/// chance turns them aside.
#[inline]
fn least_drop(fine: bool, j: u32) -> f32 {
    if fine { MIN_DROP_M * (5.0 * hash01(j) - 2.5).exp() } else { MIN_DROP_M }
}

/// Routes every land cell to the sea, crossing depressions through their lowest outlet.
/// `sinks` are land cells where water may also end, such as the bottom of closed basins.
pub fn route_drainage(mesh: &SphereMesh, elevation_m: &[f32], sinks: &[u32]) -> Drainage {
    Flood::new(mesh, elevation_m).drain(sinks)
}

/// Land whose closed depressions are filled up to their spill level: `filled[j]` is the least of
/// `max(elevation[j], filled[i] + least_drop(j))` over the neighbors `i`, from the sea up. Serves again for other sinks.
pub struct Flood<'a> {
    mesh: &'a SphereMesh,
    elevation_m: &'a [f32],
    fine: bool,
    /// What is known already of `mesh`, if it is one of those
    ground: Option<&'a Ground>,
    /// Bits of the levels: those of non-negative floats sort like them. `CUT_OFF` where water cannot leave.
    levels: Vec<AtomicU32>,
}

const CUT_OFF: u32 = u32::MAX;

impl<'a> Flood<'a> {
    pub fn new(mesh: &'a SphereMesh, elevation_m: &'a [f32]) -> Self {
        Self::over(mesh, elevation_m, None)
    }

    fn over(mesh: &'a SphereMesh, elevation_m: &'a [f32], ground: Option<&'a Ground>) -> Self {
        let n = elevation_m.len();
        let mut out = Self { mesh, elevation_m, fine: mesh.avg_edge_rad < BROAD_RAD, ground, levels: Vec::new() };
        // Most land goes down to the sea from neighbor to neighbor, and keeps its altitude.
        const UNKNOWN: u8 = 0;
        const DOWN: u8 = 1;
        const HELD: u8 = 2;
        let state: Vec<AtomicU8> = elevation_m.par_iter().map(|&h| AtomicU8::new(if h > 0.0 { UNKNOWN } else { DOWN })).collect();
        let below = |i: usize| {
            let nbs = mesh.neighbors_of(i).iter().map(|&nb| nb as usize);
            let low = nbs.min_by(|&a, &b| elevation_m[a].total_cmp(&elevation_m[b]))?;
            (elevation_m[i] > elevation_m[low] && elevation_m[i] >= elevation_m[low].max(0.0) + out.least_drop(i)).then_some(low)
        };
        (0..n).into_par_iter().with_min_len(4096).for_each_init(Vec::new, |way: &mut Vec<usize>, start| {
            way.clear();
            let mut at = start;
            let end = loop {
                match state[at].load(Relaxed) {
                    UNKNOWN => way.push(at),
                    known => break known,
                }
                match below(at) {
                    Some(low) => at = low,
                    None => break HELD,
                }
            };
            way.iter().for_each(|&i| state[i].store(end, Relaxed));
        });
        let down = |i: usize| state[i].load(Relaxed) == DOWN;
        let level = |i: usize| if elevation_m[i] > 0.0 { elevation_m[i] } else { 0.0 };
        // The rest rises from there.
        let shores: Vec<(f32, u32)> = (0..n)
            .into_par_iter()
            .filter(|&j| !down(j))
            .filter_map(|j| {
                let around = mesh.neighbors_of(j).iter().map(|&nb| nb as usize).filter(|&nb| down(nb));
                let low = around.map(level).min_by(f32::total_cmp)?;
                Some((elevation_m[j].max(low + out.least_drop(j)), j as u32))
            })
            .collect();
        out.levels = (0..n).into_par_iter().map(|i| AtomicU32::new(if down(i) { level(i).to_bits() } else { CUT_OFF })).collect();
        out.rise(&shores);
        out
    }

    /// The same as `new`, from the ways that water took on a relief much like this one: they give levels that are right
    /// almost everywhere, and never too low. `levels` only lends its room.
    fn again(ground: &'a Ground, elevation_m: &'a [f32], receiver: &[u32], mut levels: Vec<AtomicU32>) -> Self {
        let (n, mesh) = (elevation_m.len(), &ground.mesh);
        elevation_m.par_iter().map(|&h| AtomicU32::new(if h > 0.0 { CUT_OFF } else { 0 })).collect_into_vec(&mut levels);
        let out = Self { mesh, elevation_m, fine: mesh.avg_edge_rad < BROAD_RAD, ground: Some(ground), levels };
        let level = |i: usize| out.levels[i].load(Relaxed);
        (0..n).into_par_iter().with_min_len(4096).for_each_init(Vec::new, |way: &mut Vec<usize>, start| {
            way.clear();
            let mut at = start;
            while level(at) == CUT_OFF && receiver[at] as usize != at {
                way.push(at);
                at = receiver[at] as usize;
            }
            let mut water = level(at);
            for &i in way.iter().rev() {
                if water != CUT_OFF {
                    water = out.level_from(i, water);
                }
                out.levels[i].store(water, Relaxed);
            }
        });
        // Only water above the ground may find a lower way out.
        let shores: Vec<(f32, u32)> = (0..n)
            .into_par_iter()
            .filter(|&j| elevation_m[j] > 0.0 && level(j) > elevation_m[j].to_bits())
            .filter_map(|j| {
                let around = mesh.neighbors_of(j).iter().map(|&nb| level(nb as usize)).filter(|&l| l != CUT_OFF);
                let low = out.level_from(j, around.min()?);
                (low < level(j)).then_some((f32::from_bits(low), j as u32))
            })
            .collect();
        out.rise(&shores);
        out
    }

    #[inline]
    fn least_drop(&self, j: usize) -> f32 {
        self.ground.map_or_else(|| least_drop(self.fine, j as u32), |g| g.least_drop[j])
    }

    /// Level of cell `j` when water comes from a neighbor at that `level`.
    #[inline]
    fn level_from(&self, j: usize, level: u32) -> u32 {
        self.elevation_m[j].max(f32::from_bits(level) + self.least_drop(j)).to_bits()
    }

    /// Brings cells down to some levels, and the water around with them. Whatever the order in which threads come by, the
    /// lowest way out wins.
    fn rise(&self, from: &[(f32, u32)]) {
        from.par_chunks(from.len().div_ceil(64).max(1)).for_each(|from| {
            let mut rising = Rising::new();
            let lower = |rising: &mut Rising, m: f32, c: u32| {
                if self.levels[c as usize].fetch_min(m.to_bits(), Relaxed) > m.to_bits() {
                    rising.push(m, c);
                }
            };
            from.iter().for_each(|&(m, c)| lower(&mut rising, m, c));
            while let Some((m, c)) = rising.pop() {
                if self.levels[c as usize].load(Relaxed) < m.to_bits() {
                    continue; // lower since
                }
                for &nb in self.mesh.neighbors_of(c as usize) {
                    let j = nb as usize;
                    if self.elevation_m[j] > 0.0 && self.levels[j].load(Relaxed) > m.to_bits() {
                        lower(&mut rising, self.elevation_m[j].max(m + self.least_drop(j)), nb);
                    }
                }
            }
        });
    }

    /// Elevation with closed depressions filled up to their spill level.
    pub fn filled(&self) -> Vec<f32> {
        self.levels.par_iter().zip(self.elevation_m).map(|(l, &h)| match l.load(Relaxed) {
            CUT_OFF => h,
            level => f32::from_bits(level),
        }).collect()
    }

    /// Ways of the water, see `route_drainage`.
    pub fn drain(&self, sinks: &[u32]) -> Drainage {
        let (mesh, fine) = (self.mesh, self.fine);
        let levels = self.levels.par_iter().map(|l| AtomicU32::new(l.load(Relaxed))).collect();
        let wet = Self { levels, ..*self };
        wet.rise(&sinks.iter().map(|&s| (self.elevation_m[s as usize], s)).collect::<Vec<_>>());
        let reached = |i: usize| wet.levels[i].load(Relaxed) != CUT_OFF;
        let filled = wet.filled();

        let mut keys: Vec<u64> = (0..filled.len())
            .into_par_iter()
            .filter(|&i| self.elevation_m[i] > 0.0 && reached(i))
            .map(|i| u64::from(filled[i].to_bits()) << 32 | i as u64)
            .collect();
        keys.par_sort_unstable();
        let order = keys.into_par_iter().map(|k| k as u32).collect();

        let mut receiver: Vec<u32> = (0..filled.len())
            .into_par_iter()
            .map(|i| {
                let (mut steepest, mut to) = (0.0f32, i as u32);
                if self.elevation_m[i] <= 0.0 || !reached(i) {
                    return to;
                }
                for &nb in mesh.neighbors_of(i) {
                    let slope = (filled[i] - filled[nb as usize]) / hop(mesh, i, nb as usize) * turn(fine, i as u32, nb);
                    if slope > steepest {
                        (steepest, to) = (slope, nb);
                    }
                }
                to
            })
            .collect();
        for &s in sinks {
            receiver[s as usize] = s;
        }
        Drainage { receiver, order, filled }
    }

    /// Another one like it, whose sinks may change.
    pub fn copy(&self) -> Self {
        Self { levels: self.levels.par_iter().map(|l| AtomicU32::new(l.load(Relaxed))).collect(), ..*self }
    }

    /// The same as `drain` without any sink, but for `order`, which is left empty.
    pub fn ways(&self) -> Drainage {
        let filled = self.filled();
        let flows = |i: usize| self.elevation_m[i] > 0.0 && self.levels[i].load(Relaxed) != CUT_OFF;
        let receiver = (0..filled.len()).into_par_iter().map(|i| if flows(i) { self.way(&filled, i) } else { i as u32 }).collect();
        Drainage { receiver, order: Vec::new(), filled }
    }

    /// Takes the sinks `gone` from this flood, and adds those of `sinks` that it does not have yet. `full` is the flood
    /// without any. `net`, the ways of the water here, follows, except for `net.order`: gives the cells around which it
    /// has changed, and maybe a few others.
    pub fn change_sinks(&self, full: &Self, gone: &[u32], sinks: &[u32], net: &mut Drainage) -> Vec<u32> {
        let (mesh, h) = (self.mesh, self.elevation_m);
        // Spreads from some cells to all those around that `take` accepts, which must refuse them the next time.
        let spread = |from: &[u32], take: &mut dyn FnMut(u32) -> bool| {
            let mut out: Vec<u32> = from.iter().copied().filter(|&c| take(c)).collect();
            let mut k = 0;
            while k < out.len() {
                out.extend(mesh.neighbors_of(out[k] as usize).iter().copied().filter(|&nb| take(nb)));
                k += 1;
            }
            out
        };
        // Water rises again wherever it went down to those that are gone, then goes down to those that are left there.
        let mut from = spread(gone, &mut |c| {
            let level = full.levels[c as usize].load(Relaxed);
            self.levels[c as usize].swap(level, Relaxed) < level
        });
        self.rise(&sinks.iter().map(|&s| (h[s as usize], s)).collect::<Vec<_>>());
        from.extend(sinks);
        let mut moved = spread(&from, &mut |c| {
            let level = f32::from_bits(self.levels[c as usize].load(Relaxed));
            std::mem::replace(&mut net.filled[c as usize], level) != level
        });
        for k in 0..moved.len() {
            moved.extend(mesh.neighbors_of(moved[k] as usize));
        }
        moved.extend(gone);
        moved.retain(|&c| h[c as usize] > 0.0);
        moved.sort_unstable();
        moved.dedup();

        let ways: Vec<u32> = moved.par_iter().map(|&c| self.way(&net.filled, c as usize)).collect();
        for (k, way) in ways.into_iter().enumerate() {
            let before = std::mem::replace(&mut net.receiver[moved[k] as usize], way);
            if before != way {
                moved.push(before);
            }
        }
        sinks.iter().for_each(|&s| net.receiver[s as usize] = s);
        moved
    }

    /// Where the water of a cell goes, unless it is a sink: see `drain`.
    fn way(&self, filled: &[f32], i: usize) -> u32 {
        let chance = |a: u32, b: u32| if self.fine { 0.4 + 1.2 * hash01(a ^ b.rotate_left(15)) } else { 1.0 };
        let (mut steepest, mut to) = (0.0f32, i as u32);
        for &nb in self.mesh.neighbors_of(i) {
            let slope = (filled[i] - filled[nb as usize]) / hop(self.mesh, i, nb as usize) * chance(i as u32, nb);
            if slope > steepest {
                (steepest, to) = (slope, nb);
            }
        }
        to
    }
}

/// Chance turns water aside between cells of ~10 km, whose rows it would follow.
#[inline]
fn turn(fine: bool, from: u32, to: u32) -> f32 {
    if fine { 0.4 + 1.2 * hash01(from ^ to.rotate_left(15)) } else { 1.0 }
}

/// A slice that threads fill together, each one its own places.
struct Places<'a, T>(&'a [std::cell::UnsafeCell<T>]);

// SAFETY: whoever calls `at` keeps other threads away from that place.
unsafe impl<T: Send> Sync for Places<'_, T> {}

impl<'a, T> Places<'a, T> {
    fn new(all: &'a mut [T]) -> Self {
        // SAFETY: same layout, and nobody else reaches the slice meanwhile.
        Self(unsafe { &*(all as *mut [T] as *const [std::cell::UnsafeCell<T>]) })
    }

    /// SAFETY: no other thread may use place `i` at that time.
    #[allow(clippy::mut_from_ref)]
    unsafe fn at(&self, i: usize) -> &mut T {
        &mut *self.0[i].get()
    }
}

/// A land cell & what flows through it during a step of erosion.
#[derive(Clone, Copy, Default)]
struct Reach {
    cell: u32,
    /// Place of its receiver in the stretch. For a `MOUTH`, in the one downstream, or cell of the sea.
    to: u32,
    h: f32,
    area: f32,
    /// Depth of standing water, measured before digging: fresh cuts are not lakes to refill.
    lake_depth: f32,
    discharge: f32,
    upstream_area: f32,
    /// What snow adds to the ice here, less what melts
    snow: f32,
    /// Ice crossing the cell during ice ages, in cells x m per year
    ice: f32,
    /// Incision for each m above the receiver
    pace: f32,
    sediment: f32,
    lowest_donor: f32,
}

const MOUTH: u32 = 1 << 31;

/// Cells that one thread follows at one go, each after its receiver. All rivers make a tree of them: work that goes down
/// the rivers does those upstream first, each on any thread, and work that goes up does them last.
struct Stretch {
    cells: Vec<Reach>,
    /// Places of the cells that flow out of it
    mouths: Vec<u32>,
    /// What flows into it
    up: Vec<Stretch>,
}

impl Stretch {
    const CELLS: usize = 2048;

    /// Mouths of some stretches, those on the same receiver from the lowest on: what comes together is added in that order.
    fn mouths(up: &[Self]) -> impl Iterator<Item = &Reach> {
        up.iter().flat_map(|s| s.mouths.iter().rev().map(|&m| &s.cells[m as usize]))
    }
}

/// Follows rivers up, and brings down what they gather.
struct Climb<'a, K, R, G> {
    ground: &'a Ground,
    receiver: &'a [u32],
    /// Orders cells that flow to the same place.
    rank: K,
    /// A cell before anything flows into it, given the place of its receiver
    reach: R,
    /// To do once everything has
    gathered: G,
    /// Room that served already
    spare: &'a Mutex<Vec<Vec<Reach>>>,
}

impl<K: Fn(u32) -> u64 + Sync, R: Fn(u32, u32) -> Reach + Sync, G: Fn(&mut Reach) + Sync> Climb<'_, K, R, G> {
    /// Land cells whose water reaches the sea, & where: those at the same place from the lowest on
    fn mouths(&self) -> Vec<(u32, u32)> {
        if self.ground.cells.len() == self.ground.land {
            return Vec::new(); // no sea to flow to
        }
        let ends = |i: usize| self.receiver[i] as usize >= self.ground.land || self.receiver[i] as usize == i;
        let mut out: Vec<(u32, u32)> = (0..self.ground.land).into_par_iter().filter(|&i| ends(i)).map(|i| (i as u32, self.receiver[i])).collect();
        out.par_sort_unstable_by_key(|&(c, to)| (to, (self.rank)(c)));
        out
    }

    /// Erodes the basins behind `mouths`. Gives the sediment that comes out at each one.
    fn basins(&self, mouths: &[(u32, u32)], carve: &Carve) -> Vec<(u32, f32)> {
        let mut rivers = self.up(mouths);
        rivers.par_iter_mut().for_each(|s| carve.stretch(s, &[]));
        let out = Stretch::mouths(&rivers).map(|m| (m.to ^ MOUTH, m.sediment)).collect();
        self.leave(rivers);
        out
    }

    fn leave(&self, rivers: Vec<Stretch>) {
        for mut s in rivers {
            self.leave(s.up);
            s.cells.clear();
            self.spare.lock().unwrap().push(s.cells);
        }
    }

    /// Rivers that flow into `mouths`: cells & places of their receivers, those on the same one from the lowest on.
    fn up(&self, mouths: &[(u32, u32)]) -> Vec<Stretch> {
        if mouths.is_empty() {
            return Vec::new();
        }
        let mut cells = self.spare.lock().unwrap().pop().unwrap_or_else(|| Vec::with_capacity(Stretch::CELLS));
        let mut starts = Vec::new();
        let mut left: Vec<(u32, u32)> = mouths.iter().map(|&(c, to)| (c, to | MOUTH)).collect();
        let mut others = mouths.len();
        while cells.len() < Stretch::CELLS {
            let Some((c, to)) = left.pop() else { break };
            let at = cells.len() as u32;
            if to & MOUTH != 0 {
                others -= 1;
                starts.push(at);
            }
            cells.push((self.reach)(c, to));
            let first = left.len();
            left.extend(self.ground.mesh.neighbors_of(c as usize).iter().filter(|&&nb| self.receiver[nb as usize] == c).map(|&nb| (nb, at)));
            if left.len() > first + 1 {
                left[first..].sort_unstable_by_key(|&(nb, _)| (self.rank)(nb));
            }
        }
        // Mouths that it did not come to make others, beside this one.
        let (mut out, up) = rayon::join(|| self.up(&mouths[..others]), || self.up(&left[others..]));
        let bring = |cells: &mut Vec<Reach>, from: &Reach| {
            let to = &mut cells[(from.to & !MOUTH) as usize];
            to.discharge += from.discharge;
            to.upstream_area += from.upstream_area;
            to.ice += from.ice;
        };
        Stretch::mouths(&up).for_each(|m| bring(&mut cells, m));
        for at in (0..cells.len()).rev() {
            (self.gathered)(&mut cells[at]);
            let from = cells[at];
            if from.to & MOUTH == 0 {
                bring(&mut cells, &from);
            }
        }
        out.push(Stretch { cells, mouths: starts, up });
        out
    }
}

/// Digs the bed of rivers & lays their sediment.
struct Carve<'a> {
    h: Places<'a, f32>,
    sediment_m: Places<'a, f32>,
}

impl Carve<'_> {
    /// `down`: cells that this stretch flows into, none for the sea.
    fn stretch(&self, s: &mut Stretch, down: &[Reach]) {
        let Stretch { cells, up, .. } = s;
        // Implicit incision from the river mouths upward: stable, and never digs below the receiver.
        for at in 0..cells.len() {
            let to = cells[at].to;
            let base = if to & MOUTH == 0 { cells[to as usize].h } else { down.get((to ^ MOUTH) as usize).map_or(0.0, |r| r.h) };
            let r = &mut cells[at];
            if r.lake_depth <= 1.0 && r.h > base {
                let carved = (r.h + r.pace * base) / (1.0 + r.pace);
                let worn = r.h - carved;
                // SAFETY: each land cell is in a single place of a single stretch.
                let laid = unsafe { self.sediment_m.at(r.cell as usize) };
                *laid = (*laid - worn).max(0.0);
                r.sediment = worn * r.area;
                r.h = carved;
            }
        }
        up.par_iter_mut().for_each(|s| self.stretch(s, cells));
        // Sediment travels downstream, filling lakes first and settling where rivers slow down.
        let bring = |cells: &mut Vec<Reach>, from: &Reach| {
            let to = &mut cells[(from.to & !MOUTH) as usize];
            to.lowest_donor = to.lowest_donor.min(from.h);
            to.sediment += from.sediment;
        };
        Stretch::mouths(up).for_each(|m| bring(cells, m));
        for at in (0..cells.len()).rev() {
            let r = &mut cells[at];
            let deposit = if r.lake_depth > 1.0 {
                r.sediment.min(r.lake_depth * r.area)
            } else if r.lowest_donor < f32::MAX {
                let room = 0.5 * (r.lowest_donor - r.h).max(0.0) * r.area;
                (DEPOSITION * r.sediment * r.area / r.upstream_area).min(room)
            } else {
                0.0
            };
            r.sediment -= deposit;
            // SAFETY: as above
            unsafe {
                *self.h.at(r.cell as usize) = r.h + deposit / r.area;
                *self.sediment_m.at(r.cell as usize) += deposit / r.area;
            }
            let from = *r;
            if from.to & MOUTH == 0 {
                bring(cells, &from);
            }
        }
    }
}

/// Deterministic pseudo-random number in `[0, 1)`.
fn hash01(x: u32) -> f32 {
    let mut v = x.wrapping_mul(0x9E37_79B1);
    v = (v ^ (v >> 15)).wrapping_mul(0x2C1B_3C6D);
    v = (v ^ (v >> 12)).wrapping_mul(0x297A_2D39);
    ((v ^ (v >> 15)) >> 8) as f32 / (1u32 << 24) as f32
}

/// Sums `local` over everything upstream of each land cell (the cell included).
pub fn accumulate(drainage: &Drainage, elevation_m: &[f32], local: impl Fn(usize) -> f32) -> Vec<f32> {
    let mut acc = vec![0.0f32; elevation_m.len()];
    for &c in &drainage.order {
        acc[c as usize] = local(c as usize);
    }
    for &c in drainage.order.iter().rev() {
        let r = drainage.receiver[c as usize] as usize;
        if r != c as usize && elevation_m[r] > 0.0 {
            acc[r] += acc[c as usize];
        }
    }
    acc
}

/// Water leaving the ground for rivers, in m per year: what rain leaves after evaporation
/// (Turc's formula). Hot dry lands keep almost nothing.
#[inline]
pub fn runoff(moisture: f32, temperature_c: f32) -> f32 {
    drained(precipitation_mm(moisture), temperature_c)
}

#[inline]
fn drained(rain: f32, temperature_c: f32) -> f32 {
    // Even deserts drain a little of their rare storms.
    (rain - land_evaporation_mm(rain, temperature_c)).max(0.03 * rain) / 1000.0
}

/// Water that the air can take from a wet surface, in mm per year.
#[inline]
pub fn evaporation_capacity_mm(temperature_c: f32) -> f32 {
    let t = temperature_c.clamp(-15.0, 35.0);
    (300.0 + 25.0 * t + 0.05 * t * t * t).max(30.0)
}

#[inline]
pub fn land_evaporation_mm(rain_mm: f32, temperature_c: f32) -> f32 {
    let dryness = rain_mm / evaporation_capacity_mm(temperature_c);
    rain_mm / (0.9 + dryness * dryness).sqrt().max(1.0)
}

#[inline]
fn hop(mesh: &SphereMesh, i: usize, j: usize) -> f32 {
    (mesh.positions[i] - mesh.positions[j]).length().max(1e-6)
}

/// Relief being eroded.
#[derive(Clone)]
pub struct Eroded {
    pub elevation: ElevationState,
    pub traces: ErosionTraces,
}

impl Eroded {
    pub fn untouched(raw: &ElevationState) -> Self {
        let n = raw.elevation_m.len();
        let copy = |map: &[f32]| map.par_iter().copied().collect();
        Self {
            elevation: ElevationState { elevation_m: copy(&raw.elevation_m), land_norm: copy(&raw.land_norm), ..*raw },
            traces: ErosionTraces { glacial: vec![0.0; n], sediment_m: vec![0.0; n] },
        }
    }
}

/// Land of a mesh & the sea along it, numbered so that neighbors lie close in memory: each step of erosion goes over them
/// many times.
struct Ground {
    /// Their numbers in the whole mesh, those of the land first
    cells: Vec<u32>,
    mesh: SphereMesh,
    /// See `least_drop`
    least_drop: Vec<f32>,
    /// Length of the way to each of `mesh.neighbors`, & the `turn` that chance gives there
    hops: Vec<f32>,
    turns: Vec<f32>,
    shortest_hop: f32,
    /// How many cells of the land come first
    land: usize,
}

impl Ground {
    fn new(whole: &SphereMesh, h: &[f32]) -> Self {
        // Triangles come row by row, patch by patch.
        let rows = |fits: &(dyn Fn(usize) -> bool + Sync)| {
            let tri = |i: usize| u64::from(whole.vertex_tris[whole.vertex_tri_offsets[i] as usize]);
            let mut rows: Vec<u64> = (0..h.len()).into_par_iter().filter(|&i| fits(i)).map(|i| tri(i) << 32 | i as u64).collect();
            rows.par_sort_unstable();
            rows
        };
        let land = rows(&|i| h[i] > 0.0);
        let sea = rows(&|i| h[i] <= 0.0 && whole.neighbors_of(i).iter().any(|&nb| h[nb as usize] > 0.0));
        let cells: Vec<u32> = land.par_iter().chain(&sea).map(|&k| k as u32).collect();
        let mut number = vec![u32::MAX; h.len()];
        let numbers = Places::new(&mut number);
        // SAFETY: each cell comes once.
        cells.par_iter().enumerate().for_each(|(k, &c)| unsafe { *numbers.at(c as usize) = k as u32 });
        let around = |c: u32| whole.neighbors_of(c as usize).iter().map(|&nb| number[nb as usize]).filter(|&k| k != u32::MAX);
        let mut neighbor_offsets = vec![0u32; cells.len() + 1];
        neighbor_offsets[1..].par_iter_mut().zip(&cells).for_each(|(n, &c)| *n = around(c).count() as u32);
        for k in 1..neighbor_offsets.len() {
            neighbor_offsets[k] += neighbor_offsets[k - 1];
        }
        let mut neighbors = vec![0u32; neighbor_offsets[cells.len()] as usize];
        let rings = Places::new(&mut neighbors);
        cells.par_iter().zip(&neighbor_offsets).for_each(|(&c, &first)| {
            // SAFETY: each ring has its own room.
            around(c).zip(first..).for_each(|(k, at)| unsafe { *rings.at(at as usize) = k });
        });
        let positions = cells.par_iter().map(|&c| whole.positions[c as usize]).collect();
        let mesh = SphereMesh {
            subdivision: whole.subdivision,
            positions,
            lats: Vec::new(),
            lons: Vec::new(),
            areas: Vec::new(),
            triangles: Vec::new(),
            neighbor_offsets,
            neighbors,
            vertex_tri_offsets: Vec::new(),
            vertex_tris: Vec::new(),
            avg_edge_rad: whole.avg_edge_rad,
        };
        let fine = whole.avg_edge_rad < BROAD_RAD;
        let least_drop = cells.par_iter().map(|&c| least_drop(fine, c)).collect();
        let (mut hops, mut turns) = (vec![0.0f32; mesh.neighbors.len()], vec![0.0f32; mesh.neighbors.len()]);
        let (to_hops, to_turns) = (Places::new(&mut hops), Places::new(&mut turns));
        (0..land.len()).into_par_iter().for_each(|i| {
            for (at, &nb) in (mesh.neighbor_offsets[i] as usize..).zip(mesh.neighbors_of(i)) {
                // SAFETY: each ring has its own room.
                unsafe {
                    *to_hops.at(at) = hop(&mesh, i, nb as usize);
                    *to_turns.at(at) = turn(fine, cells[i], cells[nb as usize]);
                }
            }
        });
        let shortest_hop = hops[..mesh.neighbor_offsets[land.len()] as usize].par_iter().copied().reduce(|| f32::MAX, f32::min);
        Self { cells, mesh, least_drop, hops, turns, shortest_hop, land: land.len() }
    }

    /// Neighbors of a cell of the land, & how far they are
    #[inline]
    fn ring(&self, i: usize) -> (&[u32], &[f32]) {
        let ring = self.mesh.neighbor_offsets[i] as usize..self.mesh.neighbor_offsets[i + 1] as usize;
        (&self.mesh.neighbors[ring.clone()], &self.hops[ring])
    }

    #[inline]
    fn around(&self, i: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
        let (ring, hops) = self.ring(i);
        ring.iter().zip(hops).map(|(&nb, &hop)| (nb as usize, hop))
    }

    /// Steepest way down from each cell under these levels of the water, itself where there is none: see `Flood::drain`.
    fn receivers(&self, levels: &[AtomicU32], out: &mut Vec<u32>) {
        let level = |i: usize| f32::from_bits(levels[i].load(Relaxed));
        (0..self.cells.len())
            .into_par_iter()
            .map(|i| {
                let (mut steepest, mut to) = (0.0f32, i as u32);
                if i < self.land && levels[i].load(Relaxed) != CUT_OFF {
                    let (ring, hops) = self.ring(i);
                    for ((&nb, hop), turn) in ring.iter().zip(hops).zip(&self.turns[self.mesh.neighbor_offsets[i] as usize..]) {
                        let slope = (level(i) - level(nb as usize)) / hop * turn;
                        if slope > steepest {
                            (steepest, to) = (slope, nb);
                        }
                    }
                }
                to
            })
            .collect_into_vec(out);
    }

    /// Orders cells that flow to the same place.
    #[inline]
    fn rank(&self, levels: &[AtomicU32], c: u32) -> u64 {
        let rank = u64::from(levels[c as usize].load(Relaxed)) << 32 | u64::from(self.cells[c as usize]);
        if self.mesh.avg_edge_rad < BROAD_RAD { rank } else { !rank }
    }

    /// What a map of the whole mesh says of these cells
    fn pick<T: Copy + Send + Sync>(&self, map: &[T]) -> Vec<T> {
        self.cells.par_iter().map(|&c| map[c as usize]).collect()
    }

    /// The other way round: a map of the whole mesh, once these cells have their place in it
    fn put<T: Copy + Send + Sync>(&self, part: &[T], map: impl IndexedParallelIterator<Item = T>) -> Vec<T> {
        let mut out: Vec<T> = map.collect();
        let places = Places::new(&mut out);
        // SAFETY: each cell comes once.
        self.cells.par_iter().zip(part).for_each(|(&c, &v)| unsafe { *places.at(c as usize) = v });
        out
    }
}

/// Runs `steps` of the `STEPS` steps of erosion under the annual `climate` of the relief `start`.
/// Land stays land and sea stays sea.
pub fn run_erosion(
    mesh: &SphereMesh,
    params: &WorldParams,
    // Rocks, and the relief before any erosion: what is gone tells which bed is bare.
    (geology, raw): (&GeologyState, &ElevationState),
    start: &Eroded,
    climate: &ClimateState,
    steps: std::ops::Range<usize>,
) -> Eroded {
    let strength = params.erosion.strength;
    if strength <= 0.0 {
        return start.clone();
    }
    // From here to the end of the steps, maps are those of `ground`.
    let whole = mesh;
    // One by one: another order would give another sum.
    let sum_areas = || whole.areas.iter().sum::<f32>();
    let (ground, whole_area) = rayon::join(|| Ground::new(whole, &start.elevation.elevation_m), sum_areas);
    let (mesh, n) = (&ground.mesh, ground.cells.len());
    let start_h = ground.pick(&start.elevation.elevation_m);
    let raw_h = ground.pick(&raw.elevation_m);
    let temperature = ground.pick(&climate.temperature_c);
    let moisture = ground.pick(&climate.moisture);
    let suite = ground.pick(&geology.suite);
    let (mut glacial, mut sediment_m) = (ground.pick(&start.traces.glacial), ground.pick(&start.traces.sediment_m));
    let mut h = start_h.clone();

    let mean_area = whole_area / whole.cell_count() as f32;
    let area: Vec<f32> = ground.cells.par_iter().map(|&c| whole.areas[c as usize] / mean_area).collect();
    let cell_size = (4.0 * std::f32::consts::PI / whole.cell_count() as f32).sqrt();
    let step_incision = INCISION * strength / STEPS as f32;
    let step_scouring = SCOURING * strength * params.erosion.glacial / STEPS as f32;
    // Cells of 60 km in cells of this mesh: only glaciers as large as theirs leave wide troughs, or all mountains would
    // be smooth.
    let wide_area = (BROAD_RAD / mesh.avg_edge_rad).max(1.0).powi(2);
    let lapse = params.climate.lapse_rate_c_per_km / 1000.0;
    let last_step = steps.end == STEPS;
    let tables = RockTables::get();

    let rain: Vec<f32> = moisture.par_iter().map(|&m| precipitation_mm(m)).collect();
    let fine = mesh.avg_edge_rad < BROAD_RAD;
    // Their room serves at each step.
    let (mut temps, mut rock, mut receiver, mut levels, mut lake_depth) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut ice = if last_step { vec![0.0f32; n] } else { Vec::new() };
    let (mut change, mut falls, mut place) = (Vec::new(), Vec::new(), Vec::new());
    let spare = Mutex::new(Vec::new());

    for step in steps {
        crate::stop::check();
        let end = last_step && step + 1 == STEPS;
        // Peaks warm up as they are worn down.
        let temp = |i: usize| temperature[i] + lapse * (start_h[i] - h[i]).max(0.0);
        (0..n).into_par_iter().map(temp).collect_into_vec(&mut temps);
        // Water & ice that each cell gets, several cells at once
        falls.resize(n, [0.0; 2]);
        falls.par_chunks_mut(4096).enumerate().for_each(|(k, falls)| {
            let part = k * 4096..(k * 4096 + falls.len());
            for (((f, &rain), &temp), &area) in falls.iter_mut().zip(&rain[part.clone()]).zip(&temps[part.clone()]).zip(&area[part]) {
                let t = temp - ICE_AGE_COOLING_C;
                // Snow that never melts is carried down until warmer valleys melt it.
                let snow = rain / 1000.0 * smoothstep(2.0, -6.0, t);
                let melt = MELT_M_PER_C * (t - MELT_START_C).max(0.0);
                *f = [area * drained(rain, temp), area * (snow - melt)];
            }
        });
        // Hard rocks stand out while soft ones are worn into basins.
        (0..n)
            .into_par_iter()
            .map(|i| if h[i] > 0.0 { wear(tables, suite[i], raw_h[i] - h[i], moisture[i]) } else { Wear { erodibility: 1.0, stability: 1.0 } })
            .collect_into_vec(&mut rock);

        let water = if receiver.is_empty() { Flood::over(mesh, &h, Some(&ground)) } else { Flood::again(&ground, &h, &receiver, levels) };
        ground.receivers(&water.levels, &mut receiver);
        (0..n).into_par_iter().map(|i| match water.levels[i].load(Relaxed) {
            CUT_OFF => 0.0,
            level => f32::from_bits(level) - h[i],
        }).collect_into_vec(&mut lake_depth);
        levels = water.levels;
        let (marks, flows) = (Places::new(&mut glacial), Places::new(&mut ice));
        let carve = Carve { h: Places::new(&mut h), sediment_m: Places::new(&mut sediment_m) };
        let climb = Climb {
            ground: &ground,
            receiver: &receiver,
            rank: |c| ground.rank(&levels, c),
            reach: |c, to| {
                let i = c as usize;
                Reach {
                    // SAFETY: no thread but this one comes to this basin.
                    cell: c, to, h: unsafe { *carve.h.at(i) }, area: area[i], lake_depth: lake_depth[i],
                    discharge: falls[i][0], upstream_area: area[i],
                    snow: falls[i][1], ice: 0.0,
                    pace: 0.0, sediment: 0.0, lowest_donor: f32::MAX,
                }
            },
            gathered: |r: &mut Reach| {
                let i = r.cell as usize;
                r.ice = if step_scouring > 0.0 { (r.ice + r.snow).max(0.0) } else { 0.0 };
                let mut scouring = 0.0;
                if r.ice > 0.0 {
                    // Glaciers frozen to their bed do not slide: the coldest land is preserved.
                    let sliding = smoothstep(-36.0, -20.0, temps[i] - ICE_AGE_COOLING_C);
                    scouring = step_scouring * sliding * r.ice.powf(0.4);
                    let mark = smoothstep(0.02, 0.35, r.ice / wide_area) * sliding * (strength * params.erosion.glacial).min(1.0)
                        // Tongues that reach mild lands melt too fast to reshape their valley.
                        * smoothstep(MILD_C.1, MILD_C.0, temperature[i]);
                    // SAFETY: each land cell is in a single stretch.
                    unsafe {
                        *marks.at(i) = marks.at(i).max(mark);
                        if end {
                            *flows.at(i) = r.ice;
                        }
                    }
                }
                let to = receiver[i] as usize;
                if to != i {
                    r.pace = (step_incision * r.discharge.sqrt() + scouring) * rock[i].erodibility * cell_size / hop(mesh, i, to);
                }
            },
            spare: &spare,
        };
        // Basin after basin, so that their room stays in the cache.
        let mouths = climb.mouths();
        let outflow: Vec<Vec<(u32, f32)>> = mouths.par_chunks(64).map(|m| climb.basins(m, &carve)).collect();
        // What reaches the sea
        let mut deltas: Vec<(usize, f32)> = Vec::new();
        for (to, sediment) in outflow.into_iter().flatten() {
            match deltas.last_mut() {
                Some(d) if d.0 == to as usize => d.1 += sediment,
                _ => deltas.push((to as usize, 0.0 + sediment)),
            }
        }
        if fine {
            spread_silt(mesh, &mut h, &lake_depth, end.then_some(WorldSeed::from_str(&params.seed)), &mut place);
        }
        for (i, sediment) in deltas {
            if h[i] < DELTA_TOP_M && sediment > 0.0 {
                h[i] = (h[i] + sediment / area[i]).min(DELTA_TOP_M);
            }
        }

        crumble_slopes(&ground, &mut h, &area, &temps, |i| rock[i].stability, (strength * params.erosion.thermal).min(2.0), &mut change);
    }

    // What follows comes once.
    let (mesh, mut h) = (whole, ground.put(&h, start.elevation.elevation_m.par_iter().copied()));
    let traces = ErosionTraces {
        glacial: ground.put(&glacial, start.traces.glacial.par_iter().copied()),
        sediment_m: ground.put(&sediment_m, start.traces.sediment_m.par_iter().copied()),
    };
    if last_step {
        let n = mesh.cell_count();
        let named: Vec<u32> = receiver.par_iter().map(|&r| ground.cells[r as usize]).collect();
        let receiver = ground.put(&named, (0..n as u32).into_par_iter());
        if step_scouring > 0.0 {
            let none = (0..n).into_par_iter();
            let ice = ground.put(&ice, none.clone().map(|_| 0.0));
            let rock = ground.put(&rock, none.map(|_| Wear { erodibility: 1.0, stability: 1.0 }));
            dig_hollows(mesh, WorldSeed::from_str(&params.seed), &receiver, &mut h, &ice, |i| rock[i].erodibility, strength * params.erosion.glacial);
        }
        if fine {
            sink_wide_basins(mesh, &receiver, &mut h, climate);
        } else {
            sink_highland_basins(mesh, &mut h, climate);
        }
    }

    let max_land = h.par_iter().copied().reduce(|| 1.0, f32::max);
    Eroded {
        elevation: ElevationState {
            land_norm: h.par_iter().map(|&e| (e / max_land).clamp(0.0, 1.0)).collect(),
            elevation_m: h,
            sea_level_offset_m: start.elevation.sea_level_offset_m,
        },
        traces,
    }
}

/// Silt spreads all over the bottom of lakes. On fine cells, it would else build dykes one cell wide along the way of the
/// water, from one shore to the other.
/// In the end, given the seed, currents leave banks & channels in it: they shape the shores of the lakes that dry up.
/// `place` only lends its room.
fn spread_silt(mesh: &SphereMesh, h: &mut [f32], lake_depth: &[f32], end: Option<WorldSeed>, place: &mut Vec<u32>) {
    const PASSES: usize = 12;
    // Dykes that are there already are washed away too.
    let deep = |i: usize| h[i] > 0.0 && lake_depth[i] > 1.0;
    // Only the cells around them need a closer look.
    let near: Vec<AtomicBool> = (0..h.len()).into_par_iter().map(|_| AtomicBool::new(false)).collect();
    (0..h.len()).into_par_iter().filter(|&i| deep(i)).for_each(|i| mesh.neighbors_of(i).iter().for_each(|&nb| near[nb as usize].store(true, Relaxed)));
    let wet = |i: usize| deep(i) || (near[i].load(Relaxed) && h[i] > 0.0 && mesh.neighbors_of(i).iter().filter(|&&nb| deep(nb as usize)).count() > 2);
    let under: Vec<u32> = (0..h.len() as u32).into_par_iter().filter(|&i| wet(i as usize)).collect();
    // Places in `under` of the cells around, its own instead of a dry one
    place.resize(h.len(), u32::MAX);
    under.iter().zip(0..).for_each(|(&c, k)| place[c as usize] = k);
    let rings: Vec<[u32; 6]> = under.par_iter().zip(0..under.len() as u32).map(|(&c, here)| {
        let mut ring = [here; 6];
        ring.iter_mut().zip(mesh.neighbors_of(c as usize)).for_each(|(k, &nb)| if place[nb as usize] != u32::MAX { *k = place[nb as usize] });
        ring
    }).collect();
    under.iter().for_each(|&c| place[c as usize] = u32::MAX);
    let mut bottom: Vec<f32> = under.iter().map(|&c| h[c as usize]).collect();
    let mut next = Vec::new();
    for _ in 0..PASSES {
        (&bottom, &rings).into_par_iter().with_min_len(1024).map(|(&here, ring)| here + ring.iter().map(|&k| bottom[k as usize] - here).sum::<f32>() / 7.0).collect_into_vec(&mut next);
        std::mem::swap(&mut bottom, &mut next);
    }
    under.iter().zip(bottom).for_each(|(&c, m)| h[c as usize] = m);
    if let Some(seed) = end {
        let banks = Noise3D::new(seed.stage_u64("lake_banks"));
        let shaped: Vec<f32> = under.par_iter().map(|&c| {
            let i = c as usize;
            (h[i] + 40.0 * banks.fbm(mesh.positions[i], 4, 85.0, 2.1, 0.6) * smoothstep(0.0, 25.0, lake_depth[i])).max(0.5)
        }).collect();
        under.iter().zip(shaped).for_each(|(&c, m)| h[c as usize] = m);
    }
}

/// Rockfalls: the part of each drop beyond the stable slope slides onto the lower cells. The
/// amount of rock on land is conserved.
fn crumble_slopes(ground: &Ground, h: &mut [f32], area: &[f32], temps: &[f32], stability: impl Fn(usize) -> f32 + Sync, strength: f32, change: &mut Vec<f32>) {
    if strength <= 0.0 {
        return;
    }
    let steepest = STABLE_SLOPE * steeper(&ground.mesh);
    let excess = |h: &[f32], i: usize, j: usize, hop: f32, stable: f32| {
        if h[j] > 0.0 { (h[i] - h[j] - stable * hop).max(0.0) } else { 0.0 }
    };
    // Cells that lose rock, how much, all that is in excess around them & the slope that holds there
    let mut slides: Vec<(u32, [f32; 3])> = (0..ground.land).into_par_iter().filter_map(|i| {
        let hardness = steepest * stability(i);
        // Most slopes hold whatever the frost does.
        if ground.mesh.neighbors_of(i).iter().all(|&j| h[i] - h[j as usize] < 0.649 * hardness * ground.shortest_hop) {
            return None;
        }
        // Water freezing in the cracks breaks rocks most where it freezes & thaws often.
        let frost = (-((temps[i] + 2.0) / 7.0).powi(2)).exp();
        let stable = hardness * (1.0 - 0.35 * frost);
        let (total, largest) = ground.around(i).map(|(j, hop)| excess(h, i, j, hop, stable)).fold((0.0, 0.0f32), |(t, l), e| (t + e, l.max(e)));
        // A quarter of the excess per step at most, so that slopes settle without oscillating.
        (total > 0.0).then(|| (i as u32, [0.125 * strength * largest * area[i], total, stable]))
    }).collect();
    // Sums depend on the order of the cells: that of the whole mesh.
    slides.par_sort_unstable_by_key(|s| ground.cells[s.0 as usize]);
    change.resize(h.len(), 0.0);
    for &(i, [slide, total, stable]) in &slides {
        change[i as usize] -= slide;
        for (j, hop) in ground.around(i as usize) {
            change[j] += slide * excess(h, i as usize, j, hop, stable) / total;
        }
    }
    for i in slides.iter().map(|s| s.0 as usize) {
        for j in ground.around(i).map(|(j, _)| j).chain([i]) {
            h[j] += std::mem::take(&mut change[j]) / area[j];
        }
    }
}

/// Basins between high ranges sink while the ranges rise, and keep the water that the summits wring
/// out of the clouds: great lakes where it rains enough (Titicaca), salt flats elsewhere (Uyuni).
fn sink_highland_basins(mesh: &SphereMesh, h: &mut [f32], climate: &ClimateState) {
    let ring = |i: usize| mesh.neighbors_of(i).iter().map(|&nb| nb as usize);
    // A place & its lowest neighbor sink below the lowest pass around both, if that pass is high.
    let mut sites: Vec<(f32, usize, usize, f32)> = (0..h.len())
        .filter(|&i| h[i] > HIGHLAND_M)
        .filter_map(|i| {
            let low = ring(i).min_by(|&a, &b| h[a].total_cmp(&h[b]).then(a.cmp(&b)))?;
            let rim = || ring(i).chain(ring(low)).filter(|&k| k != i && k != low);
            let pass = rim().map(|k| h[k]).fold(f32::MAX, f32::min);
            let above = rim().filter(|&k| h[k] > pass + 200.0).count() as f32 / rim().count() as f32;
            let kept = pass > 0.85 * HIGHLAND_M && pass > h[i] - 450.0 && above > 0.35;
            kept.then(|| (climate.moisture[i] + 0.00012 * pass, i, low, pass))
        })
        .collect();
    sites.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut taken: Vec<usize> = Vec::new();
    // Most of them where it rains, a few in the dry shadow of the ranges.
    let (wet, dry) = (HIGHLAND_BASINS * 3 / 4, HIGHLAND_BASINS);
    let mut settle = |limit: usize, order: &mut dyn Iterator<Item = &(f32, usize, usize, f32)>| {
        for &(_, i, low, pass) in order {
            if taken.len() == limit {
                break;
            }
            if taken.iter().any(|&t| (mesh.positions[t] - mesh.positions[i]).length() < HIGHLAND_SPACING) {
                continue;
            }
            taken.push(i);
            h[i] = h[i].min(pass - HIGHLAND_DEPTH_M);
            h[low] = h[low].min(pass - 0.6 * HIGHLAND_DEPTH_M);
        }
    };
    settle(wet, &mut sites.iter());
    settle(dry, &mut sites.iter().rev());
}

/// The same where cells are so fine that a basin holds dozens of them: it spreads over the gentle ground upstream of a
/// high plain that greater heights surround.
fn sink_wide_basins(mesh: &SphereMesh, receiver: &[u32], h: &mut [f32], climate: &ClimateState) {
    const CELLS: (f32, f32) = (18.0, 80.0);
    // Whether enough cells flow through one, itself included
    let wide = |i: usize| {
        let mut up = vec![i];
        let mut k = 0;
        while k < up.len() && (up.len() as f32) < CELLS.0 {
            let c = up[k];
            up.extend(mesh.neighbors_of(c).iter().map(|&nb| nb as usize).filter(|&nb| receiver[nb] as usize == c));
            k += 1;
        }
        up.len() as f32 >= CELLS.0
    };
    let mut sites: Vec<(f32, usize)> = (0..h.len())
        .into_par_iter()
        .filter(|&i| {
            let r = receiver[i] as usize;
            if h[i] < HIGHLAND_M || r == i || h[i] - h[r] > 60.0 || !wide(i) {
                return false;
            }
            // Some 40 km around
            let far: Vec<usize> = mesh.neighbors_of(i).iter().map(|&nb| {
                let way = mesh.positions[nb as usize] - mesh.positions[i];
                mesh.nearest_cell_from((mesh.positions[i] + way * 4.0).normalize(), nb as usize)
            }).collect();
            far.iter().filter(|&&k| h[k] > h[i] + 250.0).count() * 2 >= far.len()
        })
        .map(|i| (climate.moisture[i] + 0.00012 * h[i], i))
        .collect();
    sites.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut taken: Vec<usize> = Vec::new();
    // Most of them where it rains, a few in the dry shadow of the ranges.
    for (limit, wet) in [(HIGHLAND_BASINS * 3 / 4, true), (HIGHLAND_BASINS, false)] {
        for k in 0..sites.len() {
            let i = sites[if wet { k } else { sites.len() - 1 - k }].1;
            if taken.len() >= limit {
                break;
            }
            if taken.iter().any(|&t| (mesh.positions[t] - mesh.positions[i]).length() < HIGHLAND_SPACING) {
                continue;
            }
            let r = receiver[i] as usize;
            let mut size = Rng64::new(i as u64 ^ 0x7171_CACA);
            let size = CELLS.0 + (CELLS.1 - CELLS.0) * size.next_f32();
            let sill = h[i].min(h[r]);
            let basin = spread_upstream(mesh, h, i, size, |k| k != r && h[k] < sill + 420.0 && h[k] > 0.5 * sill, |from, k| {
                (sill + 420.0 - h[k]) * if receiver[k] as usize == from { 1.5 } else { 1.0 } - 4.0e4 * (mesh.positions[k] - mesh.positions[i]).length()
            });
            if (basin.len() as f32) < CELLS.0 {
                continue;
            }
            taken.push(i);
            for (n, &k) in basin.iter().enumerate() {
                let depth = HIGHLAND_DEPTH_M * (1.0 - 0.7 * n as f32 / basin.len() as f32);
                h[k] = h[k].min(sill - depth);
            }
        }
    }
}

/// Up to `size` neighboring cells from `start` on, those with the most `pull` first, among those that `fits` accepts.
/// `pull` is told from which cell each one is reached.
fn spread_upstream(mesh: &SphereMesh, h: &[f32], start: usize, size: f32, fits: impl Fn(usize) -> bool, pull: impl Fn(usize, usize) -> f32) -> Vec<usize> {
    let ring = |i: usize| mesh.neighbors_of(i).iter().map(|&nb| nb as usize);
    let (mut patch, mut edge) = (vec![start], Vec::new());
    let mut seen = std::collections::HashSet::from([start]);
    while (patch.len() as f32) < size {
        let from = patch[patch.len() - 1];
        for k in ring(from) {
            if !seen.insert(k) {
                // Already on the edge, maybe with less pull from there
                if let Some(e) = edge.iter_mut().find(|e: &&mut (f32, usize)| e.1 == k) {
                    e.0 = e.0.max(pull(from, k));
                }
            } else if fits(k) && ring(k).all(|n| h[n] > 0.0) {
                edge.push((pull(from, k), k));
            }
        }
        let Some(best) = (0..edge.len()).max_by(|&a, &b| edge[a].0.total_cmp(&edge[b].0).then(edge[b].1.cmp(&edge[a].1))) else { break };
        patch.push(edge.swap_remove(best).1);
    }
    patch
}

/// Where glaciers merge, or leave hard rock for soft one, they dig below their outlet & leave a lake when they melt.
/// As on Earth, lakes come in districts, most of them small & a few very large, long in the way of the ice.
fn dig_hollows(mesh: &SphereMesh, seed: WorldSeed, receiver: &[u32], h: &mut [f32], ice: &[f32], softness: impl Fn(usize) -> f32 + Sync, strength: f32) {
    let ring = |i: usize| mesh.neighbors_of(i).iter().map(|&nb| nb as usize);
    // Two largest glaciers reaching a cell
    let inflow = |i: usize| ring(i).chain([i]).filter(|&k| receiver[k] as usize == i).fold((0.0f32, 0.0f32), |(a, b), k| {
        if ice[k] > a { (ice[k], a) } else { (a, b.max(ice[k])) }
    });
    let districts = Noise3D::new(seed.stage_u64("lake_districts"));
    let salt = seed.stage_u64("glacial_lakes");
    // Lakes keep their size whatever that of cells, and there are more places for small ones.
    let grain = (BROAD_RAD / mesh.avg_edge_rad).max(1.0);
    let (gentle, largest) = (160.0 * steeper(mesh) / grain, HOLLOW_LARGEST * grain * grain);
    let likely = HOLLOW_ODDS * if grain > 1.0 { 0.3 } else { 1.0 };
    // Rock gives way in some places & not in others: no shore follows the rows of cells.
    let give = |k: usize| if grain > 1.0 { (5.0 * districts.fbm(mesh.positions[k], 3, 75.0, 2.1, 0.6)).exp() } else { 1.0 };
    let mut sites: Vec<(f32, u32)> = (0..h.len() as u32).into_par_iter().filter_map(|c| {
        let i = c as usize;
        let r = receiver[i] as usize;
        // Only where the valley is gentle: steep ones drain anyway.
        if ice[i] <= 0.8 || h[r] <= 4.0 || h[i] - h[r] > gentle {
            return None;
        }
        let mut rng = Rng64::new(salt ^ (c as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let (a, b) = inflow(i);
        let merging = smoothstep(0.15, 0.8, b / a.max(1e-6));
        let soft = smoothstep(1.05, 1.6, softness(i) / softness(r).max(1e-3));
        let district = smoothstep(-0.12, 0.38, districts.fbm(mesh.positions[i], 3, 4.5, 2.2, 0.5));
        let odds = likely * strength.min(1.5) * (0.04 + 0.96 * district * district) * (0.35 + 0.45 * merging + 0.6 * soft);
        if rng.next_f32() > odds {
            return None;
        }
        // Areas follow a power law, as those of the lakes of the Earth: each size is ~2 times rarer than its half.
        let cells = HOLLOW_SMALLEST * (1.0 - rng.next_f32()).max(1e-4).powf(-1.0 / 0.85);
        // Only thick ice digs the largest.
        Some((cells.min(1.0 + 3.0 * ice[i].sqrt()).min(largest), c))
    }).collect();
    sites.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));

    // Land around a lake, that keeps it apart from the next one
    let mut taken = vec![false; h.len()];
    for (size, c) in sites {
        let i = c as usize;
        let r = receiver[i] as usize;
        if taken[i] || taken[r] {
            continue;
        }
        let sill = h[i].min(h[r]);
        // Up the valleys where most ice came from, over ground that is not much higher.
        let rise = 220.0 * steeper(mesh) / grain;
        let follow = if grain > 1.0 { 1.15 } else { 1.6 };
        let lake = spread_upstream(mesh, h, i, size.round(), |k| k != r && !taken[k] && h[k] > 4.0 && h[k] < sill + rise, |from, k| {
            ice[k].max(0.0).powf(0.4) * (1.0 - (h[k] - sill).max(0.0) / (300.0 / 220.0 * rise)) * if receiver[k] as usize == from { follow } else { 1.0 }
                * give(k)
        });
        // Deepest at the foot of the ice, shallow at the head.
        let last = lake.len();
        for (n, &k) in lake.iter().enumerate() {
            let depth = if last == 1 { crate::lakes::lone_hollow_m(size) } else { HOLLOW_M * (1.0 - 0.8 * n as f32 / last as f32) };
            h[k] = h[k].min((sill - depth).max(2.0));
        }
        for &k in &lake {
            taken[k] = true;
            ring(k).for_each(|nb| taken[nb] = true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;

    /// The plain way: the lowest water spreads first, from cell to cell.
    fn flooded_one_by_one(mesh: &SphereMesh, h: &[f32], sinks: &[u32]) -> (Vec<f32>, Vec<u32>) {
        let fine = mesh.avg_edge_rad < BROAD_RAD;
        let mut filled: Vec<f32> = h.iter().map(|h| h.max(0.0)).collect();
        let (mut seen, mut order) = (vec![false; h.len()], Vec::new());
        let mut rising: BinaryHeap<_> = (0..h.len()).filter(|&i| h[i] <= 0.0).map(|i| Reverse((0u32, i))).collect();
        for &s in sinks {
            seen[s as usize] = true;
            rising.push(Reverse((h[s as usize].to_bits(), s as usize)));
        }
        while let Some(Reverse((_, i))) = rising.pop() {
            if h[i] > 0.0 {
                order.push(i as u32);
            }
            for &nb in mesh.neighbors_of(i) {
                let j = nb as usize;
                if h[j] > 0.0 && !std::mem::replace(&mut seen[j], true) {
                    filled[j] = h[j].max(filled[i] + least_drop(fine, nb));
                    rising.push(Reverse((filled[j].to_bits(), j)));
                }
            }
        }
        (filled, order)
    }

    #[test]
    fn water_finds_the_same_ways_on_all_threads() {
        let mesh = SphereMesh::generate(6);
        let noise = Noise3D::new(5);
        // Hills full of hollows, plains without any slope, and a sea
        let ground = |p: world_core::Vec3| noise.fbm(p, 6, 3.0, 2.1, 0.6) * 2500.0 + 300.0;
        let rough: Vec<f32> = mesh.positions.iter().map(|&p| ground(p)).collect();
        let flat: Vec<f32> = rough.iter().map(|h| if *h > 0.0 { (h / 200.0).ceil() * 200.0 } else { *h }).collect();
        let dry: Vec<f32> = rough.iter().map(|h| h.abs() + 1.0).collect();
        for h in [rough, flat, dry] {
            let lowest = (0..h.len() as u32).filter(|&i| h[i as usize] > 0.0 && mesh.neighbors_of(i as usize).iter().all(|&nb| h[nb as usize] > h[i as usize]));
            let flood = Flood::new(&mesh, &h);
            for sinks in [Vec::new(), lowest.step_by(3).collect()] {
                let net = flood.drain(&sinks);
                assert!((net.filled, net.order) == flooded_one_by_one(&mesh, &h, &sinks), "{} sinks", sinks.len());
            }
        }
    }

    /// Cells of ~40 km with hills full of hollows, lakes & a sea, and the same relief a little later
    fn hills() -> (SphereMesh, Vec<f32>, Vec<f32>) {
        let mesh = SphereMesh::generate(5).cut(6);
        let noise = Noise3D::new(5);
        let h: Vec<f32> = mesh.positions.iter().map(|&p| noise.fbm(p, 7, 3.0, 2.1, 0.6) * 2500.0 + 300.0).collect();
        let later = (0..h.len()).map(|i| if h[i] > 0.0 { h[i] * (0.6 + 0.8 * hash01(i as u32)) } else { h[i] }).collect();
        (mesh, h, later)
    }

    #[test]
    fn water_of_the_step_before_tells_that_of_the_next() {
        let (mesh, h, later) = hills();
        let ground = Ground::new(&mesh, &h);
        let (h, near) = (ground.pick(&h), ground.pick(&later));
        let mut receiver = Vec::new();
        ground.receivers(&Flood::over(&ground.mesh, &h, Some(&ground)).levels, &mut receiver);
        let water = Flood::again(&ground, &near, &receiver, Vec::new());
        let plain = Flood::new(&mesh, &later).drain(&[]);
        assert!(water.filled() == ground.pick(&plain.filled));
        ground.receivers(&water.levels, &mut receiver);
        let named: Vec<u32> = receiver.iter().map(|&r| ground.cells[r as usize]).collect();
        assert!(named == ground.pick(&plain.receiver));
    }

    /// The plain way: cell after cell, up & down the rivers.
    #[test]
    fn rivers_carry_the_same_on_all_threads() {
        let (mesh, h, _) = hills();
        let n = h.len();
        let net = route_drainage(&mesh, &h, &[]);
        let some = |salt: u32, i: usize| hash01(i as u32 ^ salt.rotate_left(20));
        let donors = |i: usize| {
            let mut all: Vec<usize> = mesh.neighbors_of(i).iter().map(|&nb| nb as usize).filter(|&nb| net.receiver[nb] as usize == i).collect();
            all.sort_by(|&a, &b| net.filled[a].total_cmp(&net.filled[b]).then(a.cmp(&b)));
            all
        };
        let (mut bed, mut laid, mut sent, mut flow) = (h.clone(), vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]);
        for &c in net.order.iter().rev() {
            let i = c as usize;
            flow[i] = donors(i).iter().fold(some(1, i), |sum, &d| sum + flow[d]);
        }
        for &c in &net.order {
            let (i, base) = (c as usize, bed[net.receiver[c as usize] as usize].max(0.0));
            if net.filled[i] - h[i] <= 1.0 && bed[i] > base {
                let pace = 0.02 * flow[i].sqrt();
                bed[i] = (bed[i] + pace * base) / (1.0 + pace);
                (laid[i], sent[i]) = ((bed[i] - h[i]).max(0.0), (h[i] - bed[i]) * some(2, i));
            }
        }
        let carved = bed.clone();
        let sea = (0..n as u32).filter(|&i| h[i as usize] <= 0.0);
        for c in net.order.iter().rev().copied().chain(sea) {
            let (i, area) = (c as usize, some(2, c as usize));
            let from = donors(i);
            sent[i] = from.iter().fold(sent[i], |sum, &d| sum + sent[d]);
            if h[i] <= 0.0 {
                continue;
            }
            let (depth, lowest) = (net.filled[i] - h[i], from.iter().map(|&d| carved[d]).fold(f32::MAX, f32::min));
            let deposit = if depth > 1.0 {
                sent[i].min(depth * area)
            } else if from.is_empty() {
                0.0
            } else {
                (DEPOSITION * sent[i] * area / flow[i]).min(0.5 * (lowest - carved[i]).max(0.0) * area)
            };
            (bed[i], laid[i], sent[i]) = (carved[i] + deposit / area, laid[i] + deposit / area, sent[i] - deposit);
        }

        let ground = Ground::new(&mesh, &h);
        let (mut h, filled, mut sediment_m) = (ground.pick(&h), ground.pick(&net.filled), vec![0.0; ground.cells.len()]);
        let water = Flood::over(&ground.mesh, &h, Some(&ground));
        let (levels, mut receiver) = (water.levels, Vec::new());
        ground.receivers(&levels, &mut receiver);
        let carve = Carve { h: Places::new(&mut h), sediment_m: Places::new(&mut sediment_m) };
        let climb = Climb {
            ground: &ground,
            receiver: &receiver,
            rank: |c| ground.rank(&levels, c),
            reach: |c, to| {
                let (i, name) = (c as usize, ground.cells[c as usize] as usize);
                // SAFETY: no thread but this one comes to this basin.
                let h = unsafe { *carve.h.at(i) };
                Reach { cell: c, to, h, area: some(2, name), lake_depth: filled[i] - h, upstream_area: some(1, name), lowest_donor: f32::MAX, ..Reach::default() }
            },
            gathered: |r: &mut Reach| r.pace = 0.02 * r.upstream_area.sqrt(),
            spare: &Mutex::default(),
        };
        let reached: Vec<Vec<(u32, f32)>> = climb.mouths().par_chunks(64).map(|m| climb.basins(m, &carve)).collect();
        let mut sent_to = vec![0.0; n];
        reached.iter().flatten().for_each(|&(to, sediment)| sent_to[ground.cells[to as usize] as usize] += sediment);
        assert!(h == ground.pick(&bed));
        assert!(sediment_m == ground.pick(&laid));
        assert!((0..n).all(|i| bed[i] > 0.0 || sent_to[i] == sent[i]));
    }

    /// The plain way: each cell in turn gives rock to those around.
    #[test]
    fn slopes_crumble_the_same_on_all_threads() {
        let (mesh, _, h) = hills();
        let (temp, hard) = (|i: usize| 30.0 * hash01(i as u32) - 15.0, |i: usize| 0.02 + 0.05 * hash01(i as u32 ^ 77));
        let mut change = vec![0.0f32; h.len()];
        for i in (0..h.len()).filter(|&i| h[i] > 0.0) {
            let frost = (-((temp(i) + 2.0) / 7.0).powi(2)).exp();
            let stable = STABLE_SLOPE * steeper(&mesh) * hard(i) * (1.0 - 0.35 * frost);
            let excess = |j: usize| if h[j] > 0.0 { (h[i] - h[j] - stable * hop(&mesh, i, j)).max(0.0) } else { 0.0 };
            let all: Vec<(usize, f32)> = mesh.neighbors_of(i).iter().map(|&j| (j as usize, excess(j as usize))).collect();
            let total: f32 = all.iter().map(|a| a.1).sum();
            if total > 0.0 {
                let slide = 0.125 * all.iter().map(|a| a.1).fold(0.0, f32::max) * mesh.areas[i];
                change[i] -= slide;
                all.iter().for_each(|&(j, excess)| change[j] += slide * excess / total);
            }
        }
        let plain: Vec<f32> = (0..h.len()).map(|i| h[i] + change[i] / mesh.areas[i]).collect();
        assert!((0..h.len()).filter(|&i| plain[i] != h[i]).count() > 1000);

        let ground = Ground::new(&mesh, &h);
        let (mut h, area, names) = (ground.pick(&h), ground.pick(&mesh.areas), &ground.cells);
        let temps: Vec<f32> = names.iter().map(|&c| temp(c as usize)).collect();
        crumble_slopes(&ground, &mut h, &area, &temps, |i| hard(names[i] as usize), 1.0, &mut Vec::new());
        assert!(h == ground.pick(&plain));
    }

    /// The plain way: on the whole mesh.
    #[test]
    fn silt_spreads_the_same_on_all_threads() {
        let (mesh, h, _) = hills();
        let depth: Vec<f32> = Flood::new(&mesh, &h).filled().iter().zip(&h).map(|(f, h)| if *h > 0.0 { f - h } else { 0.0 }).collect();
        let ring = |i: usize| mesh.neighbors_of(i).iter().map(|&nb| nb as usize);
        let wet: Vec<bool> = (0..h.len()).map(|i| depth[i] > 1.0 || (h[i] > 0.0 && ring(i).filter(|&nb| depth[nb] > 1.0).count() > 2)).collect();
        let mut plain = h.clone();
        for _ in 0..12 {
            plain = (0..h.len()).map(|i| {
                let around = ring(i).filter(|&nb| wet[nb]).map(|nb| plain[nb] - plain[i]);
                if wet[i] { plain[i] + around.sum::<f32>() / 7.0 } else { plain[i] }
            }).collect();
        }
        let ground = Ground::new(&mesh, &h);
        let mut h = ground.pick(&h);
        spread_silt(&ground.mesh, &mut h, &ground.pick(&depth), None, &mut Vec::new());
        assert!(h == ground.pick(&plain) && wet.iter().filter(|&&w| w).count() > 1000);
    }
}
