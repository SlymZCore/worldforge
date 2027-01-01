//! Where rivers meet the sea.
//!
//! The coast that maps draw is not the border between land & sea cells: noise gives it gulfs, capes
//! & islets as large as a cell. Rivers must know that coast, or they would plunge into a bay, come
//! out on the other side, or push a dam of land across it. So [`Coast`] gives the drawn ground, a
//! [`Shore`] maps the land & sea around one mouth, and each river goes down to the sea on it: its
//! course ends at the first contact with the sea.
//!
//! Large rivers push that same shoreline outwards where the water is shallow & open: a [`Delta`]
//! is the drawn coast moved seawards, further in front of each arm.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use crate::ponds::Ponds;
use crate::pools::Pools;
use crate::refine::{held_freq, regional_drops, BROAD_RAD};
use rayon::prelude::*;
use world_core::lanes::{Lanes, Number};
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::{Noise3D, LANES};
use world_core::{Hand, SphereMesh, Touch, WorldParams, WorldSeed};

/// How much a region rolls, in `[0, 1]`: wide expanses without any slope at the scale of the
/// simulation stay flat in detail too. `drop_m` is the largest drop to a neighboring cell.
#[inline]
pub fn rolling<T: Number>(drop_m: T) -> T {
    T::of(0.10) + T::of(0.90) * drop_m.smoothstep(T::of(60.0), T::of(550.0))
}

/// Height (m) of the noise that makes gulfs, bays & capes, for an altitude `base_m` of the
/// simulation and its largest drop around.
#[inline]
pub fn gulf_m<T: Number>(base_m: T, drop_m: T, rough: f32) -> T {
    let band = T::of(1.0) - base_m.abs().smoothstep(T::of(650.0), T::of(2800.0));
    ((T::of(320.0 * rough) + T::of(420.0) * band) * rolling(drop_m)).min(near_sea_m(base_m, drop_m))
}

/// The same for coves, spits & islets, at the altitude `elev_m` that gulfs leave.
#[inline]
pub fn cove_m<T: Number>(elev_m: T, base_m: T, drop_m: T, rough: f32) -> T {
    let fade = |from: f32, to: f32| T::of(1.0) - elev_m.abs().smoothstep(T::of(from), T::of(to));
    let weight = fade(40.0, 620.0) * rolling(drop_m).max(fade(10.0, 90.0));
    (T::of(110.0) * weight * T::of(0.45 + 0.55 * rough)).min(T::of(0.5) * near_sea_m(base_m, drop_m))
}

/// On flat shores a few meters would move the sea by hundreds of km: noise follows the local relief.
#[inline]
fn near_sea_m<T: Number>(base_m: T, drop_m: T) -> T {
    T::of(1.2) * drop_m + T::of(0.6) * base_m.abs()
}

/// Bites & points of the shoreline, from ~14 km wide down to ~40 m: how many, the frequency of the
/// largest on the unit sphere, and how much finer each next one is.
pub const BITES: u32 = 9;
const BITE_FREQ: f32 = 455.0;
const BITE_STEP: f32 = 2.07;
/// Those that the simulation knows of, down to ~700 m: finer ones do not move the mouth of a river.
const WIDE_BITES: u32 = 5;

/// How ragged the shore is, in `[0, 1]`: waves carve the rock of headlands, while in the shelter of bays
/// currents smooth out the sand. `jut` is the noise of the coves there.
#[inline]
pub fn crag(coves: &Noise3D, at: [f64; 3], jut: f32) -> f32 {
    let wide = coves.fbm_fine([at[0] + 5.3, at[1] + 0.9, at[2] + 3.6], 2, 170.0, 2.3, 0.5);
    smoothstep(-0.17, 0.12, wide + 0.55 * jut)
}

/// Usual slope of the ground where it meets the sea (m per radian): that of the region, of its gulfs & coves.
#[inline]
pub fn shore_slope<T: Number>(base_m: T, elev_m: T, drop_m: T, rough: f32, cell_rad: f32) -> T {
    (drop_m / T::of(cell_rad.max(BROAD_RAD))).hypot(T::of(24.0) * gulf_m(base_m, drop_m, rough)).hypot(T::of(75.0) * cove_m(elev_m, base_m, drop_m, rough))
}

/// Height (m) that the bites of the shoreline add at the altitude `elev_m`. In proportion to the slope of the shore,
/// it moves the waterline by the same share of the width of each bite on flat & on steep coasts.
#[inline]
pub fn bites_m(coves: &Noise3D, at: [f64; 3], elev_m: f32, slope: f32, crag: f32, count: u32, max_freq: f32) -> f32 {
    let widest = slope / BITE_FREQ;
    let here = 1.0 - smoothstep(0.35 * widest, 1.1 * widest, elev_m.abs());
    if here <= 0.0 {
        return 0.0;
    }
    let at = [at[0] + 2.7, at[1] + 6.1, at[2] + 9.4];
    let (mut sum, mut freq, mut bold, mut mild) = (0.0f32, BITE_FREQ, 0.64f32, 0.36f32);
    for _ in 0..count {
        let seen = ((max_freq - freq) / (max_freq * 0.5)).clamp(0.0, 1.0);
        if seen <= 0.0 {
            break;
        }
        // Sand keeps wide curves only; rock is ragged at every size.
        let share = mild + (bold - mild) * crag;
        let high = share * slope * here / freq;
        // Small ones only fret the waterline itself: further out, they would sow the sea with islets.
        let near = 1.0 - smoothstep(0.25, 1.1, (elev_m + sum).abs() / high.max(1e-3));
        sum += coves.sample_sharp(at, f64::from(freq)) * high * seen * if freq > 1.5 * BITE_FREQ { near } else { 1.0 };
        freq *= BITE_STEP;
        bold *= 0.84;
        mild *= 0.68;
    }
    sum
}

/// First octave, how much finer & lower the next ones are, and their number: noise of the gulfs, then of the coves.
pub const GULFS: (u32, f32, f32, f32) = (6, 15.0, 2.12, 0.54);
pub const COVES: (u32, f32, f32, f32) = (5, 88.0, 2.15, 0.53);

/// Share of a wave of frequency `freq` that a relief which holds those up to `held` has (see `refine::held_freq`).
#[inline]
pub fn held_share(freq: f32, held: f32) -> f32 {
    if held <= 0.0 { 0.0 } else { ((held - freq) / (0.5 * held)).clamp(0.0, 1.0) }
}

/// Sum of the octaves of a noise, each times its height & `share(frequency)`, `at(frequency)` being the noise itself.
#[inline]
pub fn octaves((count, first, finer, lower): (u32, f32, f32, f32), share: impl Fn(f32) -> f32, at: impl Fn(f32) -> f32) -> f32 {
    let (mut sum, mut norm, mut freq, mut amp) = (0.0f32, 0.0f32, first, 1.0f32);
    for _ in 0..count {
        let seen = share(freq);
        if seen > 0.0 {
            sum += at(freq) * amp * seen;
        }
        norm += amp;
        amp *= lower;
        freq *= finer;
    }
    sum / norm
}

/// Frequencies at which `octaves` asks for the noise, which comes for hardly more than one of them if asked for at once.
#[inline]
fn frequencies((_, first, finer, _): (u32, f32, f32, f32)) -> [f32; LANES] {
    let mut freq = [first; LANES];
    (1..LANES).for_each(|k| freq[k] = freq[k - 1] * finer);
    freq
}

/// The noise at one of them.
#[inline]
fn known<'a>(freq: &'a [f32; LANES], noise: &'a [f32; LANES]) -> impl Fn(f32) -> f32 + Copy + 'a {
    move |f| noise[freq.iter().position(|&own| own == f).unwrap_or(0)]
}

/// A number for each of the points looked at together.
type Row = [f32; LANES];

/// Frequency, height & share of each octave, and the sum of their heights, see `octaves`.
type Waves = ([(f32, f32, f32); LANES], f32);

fn waves((count, first, finer, lower): (u32, f32, f32, f32), share: impl Fn(f32) -> f32) -> Waves {
    let (mut all, mut norm, mut freq, mut amp) = ([(0.0f32, 0.0f32, 0.0f32); LANES], 0.0f32, first, 1.0f32);
    for wave in &mut all[..count as usize] {
        *wave = (freq, amp, share(freq));
        norm += amp;
        amp *= lower;
        freq *= finer;
    }
    (all, norm)
}

/// Ground of the maps before rivers & mountains, which decides where the sea is.
#[derive(Clone, Debug)]
pub struct Coast {
    h: Vec<f32>,
    /// Slope of the simulated relief in each cell, in meters per radian.
    slopes: Vec<Vec3>,
    /// Largest drop from each cell to its neighbors, or to the regions around if cells are finer than ~60 km, before any
    /// change by hand (m).
    drops: Vec<f32>,
    /// Finest waves that `h` holds already, see `refine::held_freq`.
    pub held: f32,
    rough: f32,
    cell_rad: f32,
    gulfs: Noise3D,
    coves: Noise3D,
    /// Bends of the rivers, as drawn.
    pub meander: Noise3D,
    /// Waters that this coast cuts off from the ocean.
    pub pools: Pools,
    /// What was changed by hand, and the part of `h` that comes from there; both are empty if nothing was.
    pub hand: Hand,
    lifts: Vec<f32>,
    /// Lakes of the hollows dug that way.
    pub ponds: Ponds,
}

/// How far around a point nothing is changed by hand where `Hand::nears` sees nothing (radians).
const CALM_RAD: f32 = 0.01;
/// Finest bumps of the ground changed by hand that rivers know of, as with `WIDE_BITES` (cycles per radian).
const HAND_FREQ: f32 = 9000.0;

impl Coast {
    pub fn new(mesh: &SphereMesh, elevation_m: &[f32], params: &WorldParams) -> Self {
        Self::by_hand(mesh, elevation_m, params, Hand::new(&[], WorldSeed(0), params.planet.radius_km), Vec::new())
    }

    /// The same for a relief changed by hand: `lifts` are the heights that each cell owes to `hand` (m).
    pub fn by_hand(mesh: &SphereMesh, elevation_m: &[f32], params: &WorldParams, hand: Hand, lifts: Vec<f32>) -> Self {
        let seed = WorldSeed::from_str(&params.seed);
        let noise = |name: &str| Noise3D::new(seed.stage_u64(name));
        let (h, held) = (elevation_m, held_freq(mesh.avg_edge_rad));
        let ring = |i: usize| mesh.neighbors_of(i).iter().map(|&nb| nb as usize);
        // The brush is far finer than the cells: `ground_m` adds its heights as they are. Nor must the coast next to a
        // mountain made by hand change.
        let natural: Vec<f32> = if lifts.is_empty() { Vec::new() } else { h.iter().zip(&lifts).map(|(h, lift)| h - lift).collect() };
        let own = if lifts.is_empty() { h } else { &natural };
        let largest = |i: usize| ring(i).map(|nb| (own[nb] - own[i]).abs()).fold(0.0, f32::max);
        let slope = |i: usize| {
            let toward = |nb: usize| {
                let e = mesh.positions[nb] - mesh.positions[i];
                e * ((own[nb] - own[i]) / e.length_sq())
            };
            ring(i).map(toward).fold(Vec3::ZERO, |a, b| a + b) * (2.0 / mesh.neighbors_of(i).len() as f32)
        };
        Self {
            h: h.to_vec(),
            slopes: (0..h.len()).into_par_iter().map(slope).collect(),
            drops: if held > 0.0 { regional_drops(mesh, own) } else { (0..h.len()).into_par_iter().map(largest).collect() },
            held,
            rough: params.tectonics.relief_roughness,
            cell_rad: mesh.avg_edge_rad,
            gulfs: noise("lod_macro"),
            coves: noise("lod_micro"),
            meander: noise("lod_valley"),
            pools: Pools::none(mesh),
            hand,
            lifts,
            ponds: Ponds::default(),
        }
    }

    /// Height that a cell owes to the brush (m).
    pub fn lift_m(&self, cell: usize) -> f32 {
        self.lifts.get(cell).copied().unwrap_or(0.0)
    }

    /// What was changed by hand at `dir`, as rivers know it.
    #[inline]
    pub fn touch(&self, dir: Vec3) -> Touch {
        self.hand.at([f64::from(dir.x), f64::from(dir.y), f64::from(dir.z)], HAND_FREQ)
    }

    /// Altitude of the simulation at `dir` before any change by hand, from the planes that go through the cells around it.
    /// `weights` are those of [`SphereMesh::smooth_weights`].
    #[inline]
    pub fn regional_altitude(&self, mesh: &SphereMesh, dir: Vec3, weights: &[(usize, f32)]) -> f32 {
        let plane = |&(i, w): &(usize, f32)| {
            let h = self.h[i] - self.lift_m(i);
            // A slope must not carry land across the sea, nor the reverse.
            let shift = (dir - mesh.positions[i]).dot(self.slopes[i]);
            w * w * (h + shift.clamp(-0.75 * h.abs(), 0.75 * h.abs()))
        };
        // Squared weights keep the altitude of each cell at its center, down to the smallest bay.
        let total: f32 = weights.iter().map(|&(_, w)| w * w).sum();
        weights.iter().map(plane).sum::<f32>() / total.max(1e-9)
    }

    /// See `drops`.
    #[inline]
    pub fn drop_m(&self, cell: usize) -> f32 {
        self.drops[cell]
    }

    /// Altitude of the simulation at `dir`, the largest drop around & the share of sea cells there.
    #[inline]
    fn region(&self, mesh: &SphereMesh, dir: Vec3, near: usize) -> (f32, f32, f32) {
        let weights = mesh.smooth_weights(dir, mesh.nearest_cell_from(dir, near));
        let (mut drop, mut sea) = (0.0f32, 0.0f32);
        for &(i, w) in &weights {
            drop += w * self.drops[i];
            sea += if self.h[i] <= 0.0 { w } else { 0.0 };
        }
        (self.regional_altitude(mesh, dir, &weights), drop, sea)
    }

    /// Altitude drawn at `dir` before rivers dig it (m), or that of the lake there if the brush dug its hollow: the sea
    /// lies where it is not positive.
    /// `near` is any cell close to `dir`.
    pub fn ground_m(&self, mesh: &SphereMesh, dir: Vec3, near: usize) -> f32 {
        let elev = self.bare_m(mesh, dir, near);
        self.ponds.sample(dir, elev, self.touch(dir).lake).filter(|lake| lake.water).map_or(elev, |lake| lake.level_m)
    }

    /// The same without the lakes that the brush made.
    pub fn bare_m(&self, mesh: &SphereMesh, dir: Vec3, near: usize) -> f32 {
        let (natural, drop, sea) = self.region(mesh, dir, near);
        let touch = self.touch(dir);
        let (base, own) = (natural + touch.lift_m, 1.0 - touch.smooth);
        let gulf = if self.held > 0.0 {
            let freq = frequencies(GULFS);
            octaves(GULFS, |f| 1.0 - held_share(f, self.held), known(&freq, &self.gulfs.sample_octaves(dir, &freq, GULFS.0 as usize)))
        } else {
            self.gulfs.fbm(dir, GULFS.0, GULFS.1, GULFS.2, GULFS.3)
        };
        let mut elev = base + gulf * gulf_m(base, drop, self.rough) * own;
        if elev.abs() < 620.0 {
            let at = [f64::from(dir.x) + 3.1, f64::from(dir.y) + 7.4, f64::from(dir.z) + 1.9];
            let (jut, cove) = self.cove(at);
            let slope = shore_slope(base, elev, drop, self.rough, self.cell_rad);
            elev += cove * cove_m(elev, base, drop, self.rough) * own;
            if elev.abs() < 1.1 * slope / BITE_FREQ {
                elev += bites_m(&self.coves, at, elev, slope, crag(&self.coves, at, jut), WIDE_BITES, 1.0e9) * own;
            }
        }
        self.without_pools(dir, elev, base, natural, sea)
    }

    /// Noise of the coves at `at`: in full, then without what the cells hold.
    fn cove(&self, at: [f64; 3]) -> (f32, f32) {
        let freq = frequencies(COVES);
        let n = self.coves.sample_fine(at, &freq, COVES.0 as usize);
        let noise = known(&freq, &n);
        let jut = octaves(COVES, |_| 1.0, noise);
        (jut, if self.held > 0.0 { octaves(COVES, |f| 1.0 - held_share(f, self.held), noise) } else { jut })
    }

    /// `ground_m` at points close to each other: the same bits, several points at a time. `near` are cells close to them,
    /// then the nearest ones.
    pub(crate) fn grounds(&self, mesh: &SphereMesh, dirs: &[Vec3], near: &mut [usize], out: &mut [f32]) {
        let gulfs = waves(GULFS, |f| 1.0 - held_share(f, self.held));
        let coves = waves(COVES, |f| 1.0 - held_share(f, self.held));
        // A point without any change by hand around
        let mut calm: Option<Vec3> = None;
        for ((dirs, near), out) in dirs.chunks(LANES).zip(near.chunks_mut(LANES)).zip(out.chunks_mut(LANES)) {
            // The last point fills the lanes left.
            let at: [Vec3; LANES] = std::array::from_fn(|k| dirs[k.min(dirs.len() - 1)]);
            let p = [at.map(|p| p.x), at.map(|p| p.y), at.map(|p| p.z)];
            let (mut cells, mut natural, mut drop, mut sea) = ([usize::MAX; LANES], [0.0f32; LANES], [0.0f32; LANES], [0.0f32; LANES]);
            while let Some(k) = cells.iter().position(|&c| c == usize::MAX) {
                let cell = mesh.nearest_cell_from(at[k], near[k.min(near.len() - 1)]);
                let (inside, region) = self.regions(mesh, cell, &p);
                for j in (0..LANES).filter(|&j| j == k || inside[j]) {
                    (cells[j], natural[j], drop[j], sea[j]) = (cell, region[0].0[j], region[1].0[j], region[2].0[j]);
                }
            }
            near.copy_from_slice(&cells[..dirs.len()]);

            let (mut base, mut own, mut lake) = (natural, [1.0f32; LANES], [0.0f32; LANES]);
            if !self.hand.is_empty() {
                for (k, &dir) in dirs.iter().enumerate() {
                    if calm.is_some_and(|c| (dir - c).length_sq() < CALM_RAD * CALM_RAD) {
                        continue;
                    }
                    if !self.hand.nears(dir) {
                        calm = Some(dir);
                        continue;
                    }
                    let touch = self.touch(dir);
                    (base[k], own[k], lake[k]) = (natural[k] + touch.lift_m, 1.0 - touch.smooth, touch.lake);
                }
            }
            let (high, drop, own) = (Lanes(base), Lanes(drop), Lanes(own));
            let mut gulf = Lanes::of(0.0);
            for &(freq, amp, seen) in gulfs.0.iter().filter(|o| o.2 > 0.0) {
                gulf = gulf + Lanes(self.gulfs.sample_near(&p, freq)) * Lanes::of(amp) * Lanes::of(seen);
            }
            let mut elev = high + gulf / Lanes::of(gulfs.1) * gulf_m(high, drop, self.rough) * own;
            if elev.0.iter().any(|e| e.abs() < 620.0) {
                elev = self.with_coves(&p, &coves, [high, drop, own], elev);
            }
            // As in `without_pools`
            let (elev, level) = Self::dry_m(elev, high, Lanes(natural), Lanes(sea));
            for (k, &dir) in dirs.iter().enumerate() {
                let (elev, level) = (elev.0[k], level.0[k]);
                out[k] = if sea[k] <= 0.0 || elev >= level { elev } else { elev + (level - elev) * self.pools.raise_at(dir) };
                if !self.hand.is_empty() {
                    out[k] = self.ponds.sample(dir, out[k], lake[k]).filter(|lake| lake.water).map_or(out[k], |lake| lake.level_m);
                }
            }
        }
    }

    /// `region` at the points whose nearest cell is `cell`, and which ones they are.
    #[inline]
    fn regions(&self, mesh: &SphereMesh, cell: usize, p: &[Row; 3]) -> ([bool; LANES], [Lanes; 3]) {
        let reach = 1.10 * mesh.avg_edge_rad;
        let inv = Lanes::of(1.0 / (reach * reach));
        let from = |i: usize| { let c = mesh.positions[i]; [Lanes(p[0]) - Lanes::of(c.x), Lanes(p[1]) - Lanes::of(c.y), Lanes(p[2]) - Lanes::of(c.z)] };
        let dot = |a: [Lanes; 3], b: [Lanes; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let around = mesh.neighbors_of(cell);
        let mut weights = [(cell, [Lanes::of(0.0); 3], Lanes::of(0.0)); 7];
        let (mut sum, mut own, mut inside) = (Lanes::of(0.0), Lanes::of(0.0), Lanes::of(1.0));
        for (j, slot) in weights[..=around.len()].iter_mut().enumerate() {
            let i = if j == 0 { cell } else { around[j - 1] as usize };
            let away = from(i);
            let far = dot(away, away);
            // As in `SphereMesh::nearest_cell_from`: the lower index wins.
            if j == 0 {
                own = far;
            } else if i < cell {
                inside = own.below(far, inside, Lanes::of(0.0));
            } else {
                inside = far.below(own, Lanes::of(0.0), inside);
            }
            let near = (Lanes::of(1.0) - far * inv).max(Lanes::of(0.0));
            *slot = (i, away, near * near);
            sum = sum + slot.2;
        }
        let share = Lanes::of(1.0) / sum.max(Lanes::of(1e-9));
        let [mut high, mut total, mut drop, mut sea] = [Lanes::of(0.0); 4];
        for &(i, away, weight) in &weights[..=around.len()] {
            let (slope, h) = (self.slopes[i], self.h[i] - self.lift_m(i));
            let (most, w) = (0.75 * h.abs(), weight * share);
            let shift = dot(away, [slope.x, slope.y, slope.z].map(Lanes::of)).max(Lanes::of(-most)).min(Lanes::of(most));
            high = high + w * w * (Lanes::of(h) + shift);
            total = total + w * w;
            drop = drop + w * Lanes::of(self.drops[i]);
            if self.h[i] <= 0.0 {
                sea = sea + w;
            }
        }
        (inside.0.map(|v| v > 0.0), [high / total.max(Lanes::of(1e-9)), drop, sea])
    }

    /// Adds the coves, then the bites of the shoreline, to the altitudes `elev` that gulfs leave.
    fn with_coves(&self, p: &[Row; 3], octaves: &Waves, [base, drop, own]: [Lanes; 3], elev: Lanes) -> Lanes {
        let (one, least) = (Lanes::of(1.0), Lanes::of(620.0));
        let p = p.map(|c| c.map(f64::from));
        let at = [p[0].map(|c| c + 3.1), p[1].map(|c| c + 7.4), p[2].map(|c| c + 1.9)];
        let shifted = |by: [f64; 3]| [at[0].map(|c| c + by[0]), at[1].map(|c| c + by[1]), at[2].map(|c| c + by[2])];
        let all = &octaves.0[..COVES.0 as usize];
        let wave = |freq: f32, amp: f32| Lanes(self.coves.sample_fine_near(&at, f64::from(freq))) * Lanes::of(amp);
        let (mut known, mut cove) = ([None; LANES], Lanes::of(0.0));
        for (known, &(freq, amp, seen)) in known.iter_mut().zip(all).filter(|o| o.1.2 > 0.0) {
            let noise = wave(freq, amp);
            *known = Some(noise);
            cove = cove + noise * Lanes::of(seen);
        }
        let norm = Lanes::of(octaves.1);
        let slope = shore_slope(base, elev, drop, self.rough, self.cell_rad);
        let raised = elev + cove / norm * cove_m(elev, base, drop, self.rough) * own;
        // Higher up, there is none of all that.
        let low = |yes: Lanes, no: Lanes| elev.abs().below(least, yes, no);
        let elev = low(raised, elev);
        let most = low(Lanes::of(1.1) * slope / Lanes::of(BITE_FREQ), Lanes::of(-1.0));
        if (0..LANES).all(|k| elev.0[k].abs() >= most.0[k]) {
            return elev;
        }
        // As in `crag`: in full, with the waves that the cells hold
        let jut = known.iter().zip(all).fold(Lanes::of(0.0), |sum, (known, &(freq, amp, _))| sum + known.unwrap_or_else(|| wave(freq, amp)));
        let aside = shifted([5.3, 0.9, 3.6]);
        let wide = Lanes(self.coves.sample_fine_near(&aside, 170.0)) + Lanes(self.coves.sample_fine_near(&aside, 170.0 * 2.3)) * Lanes::of(0.5);
        let crag = (wide / Lanes::of(1.5) + Lanes::of(0.55) * (jut / norm)).smoothstep(Lanes::of(-0.17), Lanes::of(0.12));
        // As in `bites_m`
        let widest = slope / Lanes::of(BITE_FREQ);
        let here = one - elev.abs().smoothstep(Lanes::of(0.35) * widest, Lanes::of(1.1) * widest);
        let aside = shifted([2.7, 6.1, 9.4]);
        let (mut sum, mut freq, mut bold, mut mild) = (Lanes::of(0.0), BITE_FREQ, 0.64f32, 0.36f32);
        for _ in 0..WIDE_BITES {
            let high = (Lanes::of(mild) + Lanes::of(bold - mild) * crag) * slope * here / Lanes::of(freq);
            let bite = Lanes(self.coves.sample_sharp_near(&aside, f64::from(freq))) * high;
            let near = one - ((elev + sum).abs() / high.max(Lanes::of(1e-3))).smoothstep(Lanes::of(0.25), Lanes::of(1.1));
            sum = sum + if freq > 1.5 * BITE_FREQ { bite * near } else { bite };
            freq *= BITE_STEP;
            bold *= 0.84;
            mild *= 0.68;
        }
        elev.abs().below(most, elev + sum * own, elev)
    }

    /// The part of `ground_m` that finer cells, able to hold waves up to `limit`, start from.
    pub fn wide_m(&self, mesh: &SphereMesh, dir: Vec3, near: usize, limit: f32) -> f32 {
        let (base, drop, _) = self.region(mesh, dir, near);
        let elev = base + octaves(GULFS, |f| held_share(f, limit), |f| self.gulfs.sample(dir * f)) * gulf_m(base, drop, self.rough);
        let at = [f64::from(dir.x) + 3.1, f64::from(dir.y) + 7.4, f64::from(dir.z) + 1.9];
        elev + octaves(COVES, |f| held_share(f, limit), |f| self.coves.fbm_fine(at, 1, f64::from(f), 2.0, 0.5)) * cove_m(elev, base, drop, self.rough)
    }

    /// The same once the final relief is known: noise digs no pools of sea water behind this coast.
    pub fn settled(mut self, mesh: &SphereMesh) -> Self {
        self.pools = Pools::of(mesh, &self.h, &self);
        self
    }

    /// Altitude `elev_m` of the noise at `dir`, raised where sea water could not come. `base_m` is that of the
    /// simulation, `natural_m` the same before any change by hand, and `sea` the share of sea cells around.
    #[inline]
    pub fn without_pools(&self, dir: Vec3, elev_m: f32, base_m: f32, natural_m: f32, sea: f32) -> f32 {
        let (elev_m, level) = Self::dry_m(elev_m, base_m, natural_m, sea);
        if sea <= 0.0 || elev_m >= level {
            return elev_m;
        }
        elev_m + (level - elev_m) * self.pools.raise_at(dir)
    }

    /// Altitude before pools are raised, and the one that they rise to.
    #[inline]
    fn dry_m<T: Number>(elev_m: T, base_m: T, natural_m: T, sea: T) -> (T, T) {
        let (none, low) = (T::of(0.0), T::of(3.0));
        // Far from any coast there is none at all, not even at the bottom of a pit dug by hand.
        let inland = none.below(base_m.max(natural_m), T::of(1.0) - sea.smoothstep(none, T::of(0.05)), none);
        let elev_m = elev_m + (low - elev_m).max(none) * inland;
        // The whole hollow rises towards the altitude of the region, or rivers would have to climb out of it; low
        // hills stand where it was deepest: flats a hand above the sea would look like a beach.
        (elev_m, (low + T::of(0.30) * (low - elev_m).max(none).min(T::of(120.0))).max(T::of(0.7) * base_m.min(T::of(600.0))))
    }
}

/// Points on a side of a [`Shore`], and its half-width in cells: the second one serves where noise
/// has pushed the sea far away.
const SIDE: usize = 44;
const HALF: [f32; 2] = [1.2, 2.6];
/// Points looked at together: so many along a row, in so many rows.
const PATCH: (usize, usize) = (4, LANES / 4);
/// Smallest stretch of water that counts as the sea, in cells squared (~450 km2): rivers go past
/// smaller ones.
const SMALLEST_SEA: f32 = 0.125;
/// Straight stretch of water that no lagoon has, in cells (~4 km).
const WIDE_WATER: f32 = 0.07;
/// Step along courses & rays, in cells (~600 m).
const STRIDE: f32 = 0.010;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ground {
    /// Nobody has looked there yet.
    Unknown,
    Land,
    /// Low ground cut off from the sea: rivers fill it.
    Pool,
    Sea,
}

/// Land & sea around a river mouth, looked at only as far as its ways down to the sea need.
pub struct Shore<'a> {
    coast: &'a Coast,
    mesh: &'a SphereMesh,
    cell: usize,
    cell_rad: f32,
    /// Half-width (radians).
    half: f32,
    center: Vec3,
    east: Vec3,
    north: Vec3,
    seen: RefCell<Seen>,
}

/// What is known of each point of the grid of a [`Shore`].
struct Seen {
    /// Altitude (m), `NAN` if unknown
    ground_m: Vec<f32>,
    /// Whether the nearest cell is one of the sea
    offshore: Vec<bool>,
    kind: Vec<Ground>,
}

impl<'a> Shore<'a> {
    pub fn around(coast: &'a Coast, mesh: &'a SphereMesh, cell: usize) -> Self {
        Self::as_wide(coast, mesh, cell, mesh.avg_edge_rad)
    }

    /// The same as wide as around a cell of `cell_rad`.
    pub fn as_wide(coast: &'a Coast, mesh: &'a SphereMesh, cell: usize, cell_rad: f32) -> Self {
        let near = Self::within(coast, mesh, cell, HALF[0], cell_rad);
        if near.has_sea() {
            return near;
        }
        let far = Self::within(coast, mesh, cell, HALF[1], cell_rad);
        far.keep_a_pond();
        far
    }

    fn within(coast: &'a Coast, mesh: &'a SphereMesh, cell: usize, half: f32, cell_rad: f32) -> Self {
        let center = mesh.positions[cell];
        let (east, north) = center.tangent_basis();
        let seen = Seen { ground_m: vec![f32::NAN; SIDE * SIDE], offshore: vec![false; SIDE * SIDE], kind: vec![Ground::Unknown; SIDE * SIDE] };
        Self { coast, mesh, cell, cell_rad, half: half * cell_rad, center, east, north, seen: RefCell::new(seen) }
    }

    fn has_sea(&self) -> bool {
        // Most often, it is where the cells around have it.
        let cells = self.mesh.neighbors_of(self.cell).iter().map(|&nb| nb as usize).filter(|&nb| self.coast.h[nb] <= 0.0);
        let likely = cells.filter_map(|nb| self.locate(self.mesh.positions[nb])).map(|(x, y)| y as usize * SIDE + x as usize);
        likely.chain(0..SIDE * SIDE).any(|k| self.kind(&mut self.seen.borrow_mut(), k) == Ground::Sea)
    }

    /// Where there is no sea at all, better a pond than nothing.
    fn keep_a_pond(&self) {
        let seen = &mut *self.seen.borrow_mut();
        let pools: Vec<Vec<usize>> = (0..SIDE * SIDE).map(|k| self.flood(seen, k)).collect();
        if !seen.kind.contains(&Ground::Sea) {
            let pond = pools.iter().filter(|p| p.iter().any(|&k| seen.offshore[k])).max_by_key(|p| p.len());
            pond.into_iter().flatten().for_each(|&k| seen.kind[k] = Ground::Sea);
        }
    }

    /// Altitude at a point of the grid, worked out along with its neighbors.
    fn height_m(&self, seen: &mut Seen, k: usize) -> f32 {
        if seen.ground_m[k].is_nan() {
            let corner = k / SIDE / PATCH.1 * PATCH.1 * SIDE + k % SIDE / PATCH.0 * PATCH.0;
            let points: [usize; PATCH.0 * PATCH.1] = std::array::from_fn(|j| corner + j / PATCH.0 * SIDE + j % PATCH.0);
            let (mut near, mut ground_m) = ([self.cell; PATCH.0 * PATCH.1], [0.0; PATCH.0 * PATCH.1]);
            self.coast.grounds(self.mesh, &points.map(|k| self.point(k)), &mut near, &mut ground_m);
            for (j, k) in points.into_iter().enumerate() {
                (seen.ground_m[k], seen.offshore[k]) = (ground_m[j], self.coast.h[near[j]] <= 0.0);
            }
        }
        seen.ground_m[k]
    }

    fn kind(&self, seen: &mut Seen, k: usize) -> Ground {
        self.flood(seen, k);
        seen.kind[k]
    }

    /// Finds out what an unknown point is, and if it is water all that goes with it, or enough to tell that this is the sea.
    fn flood(&self, seen: &mut Seen, start: usize) -> Vec<usize> {
        if seen.kind[start] != Ground::Unknown {
            return Vec::new();
        }
        if self.height_m(seen, start) > 0.0 {
            seen.kind[start] = Ground::Land;
            return Vec::new();
        }
        // Wide stretches of water are the sea, and so is what goes on out of the grid from a sea cell.
        let least = (SMALLEST_SEA * (0.5 * (SIDE - 1) as f32 * self.cell_rad / self.half).powi(2)) as usize;
        let edge = |k: usize| [k % SIDE, k / SIDE].iter().any(|v| [0, SIDE - 1].contains(v));
        let (mut pool, mut at, mut sea) = (vec![start], 0, false);
        seen.kind[start] = Ground::Pool;
        while at < pool.len() && !sea {
            for (nb, _) in around(pool[at]).filter(|a| a.1) {
                if seen.kind[nb] != Ground::Unknown {
                    sea |= seen.kind[nb] == Ground::Sea;
                } else if self.height_m(seen, nb) > 0.0 {
                    seen.kind[nb] = Ground::Land;
                } else {
                    seen.kind[nb] = Ground::Pool;
                    pool.push(nb);
                }
            }
            at += 1;
            sea |= pool.len() >= least;
        }
        if sea || (pool.iter().any(|&k| seen.offshore[k]) && pool.iter().any(|&k| edge(k))) {
            pool.iter().for_each(|&k| seen.kind[k] = Ground::Sea);
        }
        pool
    }

    /// Shortest way from a point of the grid down to the sea, both included: it avoids heights & pools, and chance makes it
    /// wind.
    fn downhill(&self, from: usize) -> Option<Vec<usize>> {
        let seen = &mut *self.seen.borrow_mut();
        // What it costs to go on from a point to one of its neighbors
        let toll = |seen: &Seen, k: usize, straight: bool| {
            let toll = if seen.kind[k] == Ground::Pool { 5.0 } else { 1.0 + (seen.ground_m[k] / 80.0).min(3.0) };
            toll * (0.7 + 0.6 * chance(self.cell, k)) * if straight { 1.0 } else { 1.414 }
        };
        // First from there, only to know which points are close enough to matter
        let (mut cost, mut heap) = (vec![f32::MAX; SIDE * SIDE], BinaryHeap::from([Reverse((0u32, from as u32))]));
        let (mut close, mut limit) = (vec![false; SIDE * SIDE], f32::MAX);
        let mut seas = Vec::new();
        cost[from] = 0.0;
        while let Some(Reverse((bits, k))) = heap.pop() {
            let (so_far, k) = (f32::from_bits(bits), k as usize);
            if so_far > limit {
                break;
            }
            if so_far > cost[k] {
                continue;
            }
            close[k] = true;
            if self.kind(seen, k) == Ground::Sea {
                // Sums made in another order differ by their last digits.
                limit = limit.min(so_far * 1.0001 + 1e-3);
                seas.push(k);
                continue;
            }
            for (nb, straight) in around(k) {
                let through = so_far + toll(seen, k, straight);
                if through < cost[nb] {
                    cost[nb] = through;
                    heap.push(Reverse((through.to_bits(), nb as u32)));
                }
            }
        }
        // Then from the sea up
        let mut next = vec![u32::MAX; SIDE * SIDE];
        cost.fill(f32::MAX);
        heap.clear();
        for k in seas {
            cost[k] = 0.0;
            heap.push(Reverse((0u32, k as u32)));
        }
        while let Some(Reverse((bits, k))) = heap.pop() {
            let k = k as usize;
            if k == from {
                break;
            }
            if f32::from_bits(bits) > cost[k] {
                continue;
            }
            for (nb, straight) in around(k).filter(|a| close[a.0] && seen.kind[a.0] != Ground::Sea) {
                let through = cost[k] + toll(seen, nb, straight);
                if through < cost[nb] {
                    cost[nb] = through;
                    next[nb] = k as u32;
                    heap.push(Reverse((through.to_bits(), nb as u32)));
                }
            }
        }
        let mut way = vec![from];
        while seen.kind[way[way.len() - 1]] != Ground::Sea {
            let k = next[way[way.len() - 1]];
            if k == u32::MAX {
                return None;
            }
            way.push(k as usize);
        }
        Some(way)
    }

    fn point(&self, k: usize) -> Vec3 {
        let at = |v: usize| (2.0 * v as f32 / (SIDE - 1) as f32 - 1.0) * self.half;
        (self.center + self.east * at(k % SIDE) + self.north * at(k / SIDE)).normalize()
    }

    /// Position on the grid, if it lies there.
    fn locate(&self, dir: Vec3) -> Option<(f32, f32)> {
        let d = dir - self.center;
        let at = |v: f32| (v / self.half + 1.0) * 0.5 * (SIDE - 1) as f32;
        let (x, y) = (at(d.dot(self.east)), at(d.dot(self.north)));
        let inside = |v: f32| (0.0..(SIDE - 1) as f32).contains(&v);
        (inside(x) && inside(y)).then_some((x, y))
    }

    fn ground_m(&self, dir: Vec3) -> f32 {
        self.coast.ground_m(self.mesh, dir, self.cell)
    }

    /// The same along a line.
    fn heights_m(&self, dirs: &[Vec3]) -> Vec<f32> {
        let mut out = vec![0.0; dirs.len()];
        self.coast.grounds(self.mesh, dirs, &mut vec![self.cell; dirs.len()], &mut out);
        out
    }

    /// True in the sea, false on land & in pools.
    pub fn is_sea(&self, dir: Vec3) -> bool {
        self.ground_m(dir) <= 0.0 && self.is_open(dir)
    }

    /// Whether the water at `dir` is that of the sea.
    fn is_open(&self, dir: Vec3) -> bool {
        let Some((x, y)) = self.locate(dir) else { return true };
        let k = y as usize * SIDE + x as usize;
        let near = [k, k + 1, k + SIDE, k + SIDE + 1].map(|k| (self.kind(&mut self.seen.borrow_mut(), k) == Ground::Sea).then(|| self.point(k) - dir));
        if near.iter().all(Option::is_none) {
            return false;
        }
        // Nor is a lagoon the sea because a point of the grid nearby is: water must lead there, or go on for a while.
        let open = |to: Vec3| {
            let way: [Vec3; 7] = std::array::from_fn(|j| (dir + to * ((j + 1) as f32 / 7.0)).normalize());
            self.heights_m(&way).iter().all(|&m| m <= 0.0)
        };
        near.into_iter().flatten().any(|to| open(to * 0.86))
            || (0..12).any(|a| {
                let a = a as f32 * std::f32::consts::TAU / 12.0;
                open((self.east * a.cos() + self.north * a.sin()) * (WIDE_WATER * self.cell_rad))
            })
    }

    /// Course of a river from `start`, where it flows along `along`, to its first contact with the
    /// sea: points ~`STRIDE` apart, the last one on the shoreline. `None` if it starts in the sea
    /// or if there is none around.
    pub fn way_down(&self, start: Vec3, along: Vec3) -> Option<Vec<Vec3>> {
        if self.is_sea(start) {
            return None;
        }
        let step = 2.0 * self.half / (SIDE - 1) as f32;
        let mut line = vec![start];
        // The river does not turn at once.
        let ahead = (start + along * (1.6 * step)).normalize();
        let from = if along.length_sq() > 0.5 && !self.is_sea(ahead) && !self.is_sea((start + ahead).normalize()) {
            line.push(ahead);
            ahead
        } else {
            start
        };
        let (x, y) = self.locate(from)?;
        let way = self.downhill((y.round() as usize) * SIDE + x.round() as usize)?;
        let (sea, land) = way.split_last()?;
        line.extend(land.iter().map(|&k| self.point(k)).filter(|&p| (p - from).length() > 1.2 * step));
        line.push(self.point(*sea));

        // Round off the corners of the grid, then follow the curve down to the water.
        for _ in 0..4 {
            let old = line.clone();
            for j in 1..line.len() - 1 {
                line[j] = (old[j - 1] + old[j] * 2.0 + old[j + 1]).normalize();
            }
        }
        let mut out = vec![start];
        for pair in line.windows(2) {
            let steps = ((pair[1] - pair[0]).length() / (STRIDE * self.cell_rad)).ceil().max(1.0) as usize;
            out.extend((1..=steps).map(|j| (pair[0] + (pair[1] - pair[0]) * (j as f32 / steps as f32)).normalize()));
        }
        let heights = self.heights_m(&out);
        // The shore is finer than the grid: without any contact, the last point is as good as any.
        if let Some(wet) = (1..out.len()).find(|&j| heights[j] <= 0.0 && self.is_open(out[j])) {
            let (mut land, mut sea) = (out[wet - 1], out[wet]);
            for _ in 0..6 {
                let mid = (land + sea).normalize();
                if self.is_sea(mid) { sea = mid } else { land = mid }
            }
            out.truncate(wet);
            out.push(sea);
        }
        Some(out)
    }

    /// Point at most `far` (radians) beyond `from` towards `along`, with nothing but sea on the way.
    pub fn out_at_sea(&self, from: Vec3, along: Vec3, far: f32) -> Vec3 {
        let mut last = from;
        for k in 1..=8 {
            let p = (from + along * (far * k as f32 / 8.0)).normalize();
            if !self.is_sea(p) {
                break;
            }
            last = p;
        }
        last
    }
}

/// Neighbors of a point of the grid, and whether they share its row or column.
fn around(k: usize) -> impl Iterator<Item = (usize, bool)> {
    let (x, y) = ((k % SIDE) as i32, (k / SIDE) as i32);
    let side = 0..SIDE as i32;
    (0..9).filter(|&j| j != 4).map(move |j| (x + j % 3 - 1, y + j / 3 - 1)).filter(move |(a, b)| side.contains(a) && side.contains(b))
        .map(move |(a, b)| ((b * SIDE as i32 + a) as usize, a == x || b == y))
}

fn chance(a: usize, b: usize) -> f32 {
    let mut v = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA6B);
    v = (v ^ (v >> 15)).wrapping_mul(0x2C1B_3C6D);
    v = (v ^ (v >> 12)).wrapping_mul(0x297A_2D39);
    ((v ^ (v >> 15)) >> 8) as f32 / (1u32 << 24) as f32
}

/// Rays of a delta, and the angle of the last ones off its axis (radians).
const RAYS: usize = 33;
const OPEN: f32 = 1.4;
/// Farthest shore that a delta moves, in cells from its apex.
const FARTHEST: f32 = 1.0;

/// Land built by a river in front of the drawn coast, seen from where its arms part.
#[derive(Clone, Debug)]
pub struct Delta {
    pub apex: Vec3,
    axis: Vec3,
    side: Vec3,
    /// Distance from the apex to the coast as it was, then as it is, along each ray (radians).
    shore: [f32; RAYS],
    front: [f32; RAYS],
    reach: f32,
    cell_rad: f32,
    /// Direction of the arms, off the axis (radians): the river itself comes first.
    pub arms: Vec<f32>,
}

impl Delta {
    /// Delta of the river that flows from `apex` to `mouth`, on the shoreline, building up to
    /// `advance` cells into the sea with up to `arms` side arms. `others` are the mouths around, that
    /// must stay open, and `built` the deltas already there. `None` where the sea is too narrow or deep.
    pub fn build(shore: &Shore, apex: Vec3, mouth: Vec3, advance: f32, arms: usize, others: &[Vec3], built: &[&Delta]) -> Option<Self> {
        let cell_rad = shore.cell_rad;
        let axis = mouth - apex;
        let axis = (axis - apex * axis.dot(apex)).normalize();
        let mut out = Self {
            apex, axis, side: apex.cross(axis), cell_rad, reach: 0.0,
            shore: [FARTHEST * cell_rad; RAYS], front: [0.0; RAYS], arms: vec![0.0],
        };
        let salt = |k: usize| chance(shore.cell ^ 0x3A7, k) - 0.5;
        for k in 0..arms {
            let turn = 0.42 + 0.44 * (k / 2) as f32 + 0.16 * salt(k);
            out.arms.push(if (k % 2 == 0) == (salt(77) > 0.0) { turn } else { -turn });
        }
        let stride = 1.5 * STRIDE * cell_rad;
        for k in 0..RAYS {
            let angle = angle_of(k);
            let steps = (FARTHEST * cell_rad / stride) as usize;
            let Some(first) = (1..steps).find(|&j| shore.is_sea(out.at(j as f32 * stride, angle))) else { continue };
            let from = first as f32 * stride;
            out.shore[k] = from;
            let widest = (1.15 * advance * cell_rad / stride) as usize + 1;
            // Never more than a third of the way to the other side.
            let open = (1..=3 * widest).find(|&j| !shore.is_sea(out.at(from + j as f32 * stride, angle))).unwrap_or(3 * widest);
            let lobes = out.arms.iter().map(|a| (-((angle - a) / 0.17).powi(2)).exp()).fold(0.0, f32::max);
            let spread = (std::f32::consts::FRAC_PI_2 * (angle / 1.25).clamp(-1.0, 1.0)).cos().max(0.0);
            let mut grown = (advance * cell_rad * spread * (0.60 + 0.50 * lobes)).min(open as f32 * stride / 3.0);
            let depth = -shore.ground_m(out.at(from + 0.7 * grown, angle));
            grown *= 1.0 - smoothstep(60.0, 220.0, depth);
            let (a, b) = (out.at(from, angle), out.at(from + grown, angle));
            let clear = others.iter().map(|&o| away(o, a, b)).fold(f32::MAX, f32::min) / cell_rad;
            grown *= smoothstep(0.05, 0.14, clear);
            if built.iter().any(|d| d.holds(a, 0.04) || d.holds(b, 0.04)) {
                grown = 0.0;
            }
            out.front[k] = from + grown;
        }
        // Coasts that turn away leave no spike of land behind them.
        for pass in [true, false] {
            for j in 1..RAYS {
                let (k, from) = if pass { (j, j - 1) } else { (RAYS - 1 - j, RAYS - j) };
                if out.front[from] > 0.0 {
                    let most = out.front[from] + 0.06 * cell_rad;
                    out.front[k] = if out.front[k] > 0.0 { out.front[k].min(most) } else { 0.0 };
                }
            }
        }
        let middle = RAYS / 2;
        let grown = |k: usize| out.front[k] - out.shore[k];
        if (middle - 1..=middle + 1).any(|k| grown(k) < 0.35 * advance * cell_rad) {
            return None;
        }
        out.reach = out.front.iter().copied().fold(0.0, f32::max);
        // Arms only go where they build something.
        let arms: Vec<f32> = out.arms.iter().copied().filter(|&a| { let (s, f) = out.edges(a); f - s > 0.25 * advance * cell_rad }).collect();
        out.arms = arms;
        Some(out)
    }

    /// Point at `r` radians of the apex, `angle` off the axis.
    pub fn at(&self, r: f32, angle: f32) -> Vec3 {
        (self.apex + (self.axis * angle.cos() + self.side * angle.sin()) * r).normalize()
    }

    /// Distances from the apex to the former coast & to the present one.
    pub fn edges(&self, angle: f32) -> (f32, f32) {
        let t = ((angle / OPEN + 1.0) * 0.5).clamp(0.0, 1.0) * (RAYS - 1) as f32;
        let k = (t as usize).min(RAYS - 2);
        let f = t - k as f32;
        (lerp(self.shore[k], self.shore[k + 1], f), lerp(self.front[k], self.front[k + 1], f))
    }

    fn polar(&self, dir: Vec3) -> (f32, f32) {
        let d = dir - self.apex;
        (d.length(), d.dot(self.side).atan2(d.dot(self.axis)))
    }

    /// True within `margin` cells of the land it builds.
    pub fn holds(&self, dir: Vec3, margin: f32) -> bool {
        let (r, angle) = self.polar(dir);
        let (shore, front) = self.edges(angle);
        let margin = margin * self.cell_rad;
        angle.abs() < OPEN && front > shore && r > shore - margin && r < front + margin
    }

    /// Land that fills the sea at `dir`, and how marshy the plain around the arms is there, in `[0, 1]`.
    /// `edge` is a noise that gives the front its bays & points.
    pub fn cover(&self, dir: Vec3, edge: impl Fn(Vec3) -> f32) -> (f32, f32) {
        let (r, angle) = self.polar(dir);
        if r > self.reach * 1.2 || angle.abs() >= OPEN {
            return (0.0, 0.0);
        }
        let edge = edge(dir);
        // Its sides wind as its front does, or they would run straight from the apex.
        let angle = angle + 0.09 * edge;
        let (shore, front) = self.edges(angle);
        let grown = (front - shore).max(0.0);
        // Nothing is built behind the former coast: lifted there, low ground would end in a long straight step.
        let ashore = smoothstep(0.80 * shore, 0.98 * shore, r);
        let r = r - 0.45 * grown * edge;
        let built = ashore * smoothstep(0.0, 0.03 * self.cell_rad, grown) * (1.0 - smoothstep(front - 0.35 * grown, front, r));
        // Its marshes fade into the country behind, & give way to beaches on the sides.
        let fan = 1.0 - smoothstep(0.15, 0.80, angle.abs() / OPEN + 0.35 * edge);
        let old = smoothstep(0.05, 0.95, r / shore.max(1e-6) + 0.30 * edge);
        let plain = fan * old * (1.0 - smoothstep(front, 1.05 * front, r));
        (built, plain)
    }
}

fn angle_of(ray: usize) -> f32 {
    (2.0 * ray as f32 / (RAYS - 1) as f32 - 1.0) * OPEN
}

/// Distance from `p` to the segment `a`-`b`.
pub fn away(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let (ab, ap) = (b - a, p - a);
    let t = (ap.dot(ab) / ab.length_sq().max(1e-20)).clamp(0.0, 1.0);
    (ap - ab * t).length()
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_core::{Stroke, Tool};

    /// A coast of low shores on cells of ~40 km, with some of them dug by hand
    fn coast(mesh: &SphereMesh) -> Coast {
        let (params, noise) = (WorldParams::default(), Noise3D::new(3));
        let path = (0..40).map(|k| [4.0 * f64::from(k) - 80.0, 9.0 * f64::from(k)]).collect();
        let edits = [Stroke { tool: Tool::Raise, radius_km: 400.0, hardness: 0.5, amount: -300.0, biome: None, path }];
        let hand = Hand::new(&edits, WorldSeed(1), params.planet.radius_km);
        let lifts: Vec<f32> = mesh.positions.iter().map(|p| hand.at([p.x, p.y, p.z].map(f64::from), HAND_FREQ).lift_m).collect();
        let h: Vec<f32> = mesh.positions.iter().zip(&lifts).map(|(&p, lift)| 900.0 * noise.fbm(p, 8, 2.0, 2.1, 0.5) + lift).collect();
        Coast::by_hand(mesh, &h, &params, hand, lifts).settled(mesh)
    }

    fn shores<'a>(mesh: &'a SphereMesh, coast: &'a Coast) -> impl Iterator<Item = usize> + 'a {
        (0..mesh.cell_count()).filter(|&i| coast.h[i] > 0.0 && mesh.neighbors_of(i).iter().any(|&nb| coast.h[nb as usize] <= 0.0))
    }

    #[test]
    fn many_points_have_the_same_ground_as_one() {
        let mesh = SphereMesh::generate(5).cut(world_core::sphere::FINE_CUTS);
        let coast = coast(&mesh);
        let mut raised = 0;
        for i in shores(&mesh, &coast).step_by(23) {
            let (east, north) = mesh.positions[i].tangent_basis();
            let dirs: Vec<Vec3> = (0..901).map(|k| {
                let at = |v: usize| (v as f32 / 14.5 - 1.0) * 1.5 * mesh.avg_edge_rad;
                (mesh.positions[i] + east * at(k % 30) + north * at(k / 30)).normalize()
            }).collect();
            let (mut near, mut found) = (vec![i; dirs.len()], vec![0.0; dirs.len()]);
            coast.grounds(&mesh, &dirs, &mut near, &mut found);
            for (k, &dir) in dirs.iter().enumerate() {
                assert_eq!(near[k], mesh.nearest_cell_from(dir, i));
                let plain = coast.ground_m(&mesh, dir, i);
                assert!(found[k] == plain, "{} instead of {plain} m at point {k} around cell {i}", found[k]);
                raised += (coast.pools.raise_at(dir) > 0.0) as usize;
            }
        }
        assert!(raised > 100, "Only {raised} points in pools");
    }

    /// Kind of all points of a [`Shore`], and the next one on the way from each down to the sea, without any shortcut.
    fn plain(shore: &Shore, wide: bool) -> (Vec<Ground>, Vec<u32>) {
        let (coast, mesh) = (shore.coast, shore.mesh);
        let ground: Vec<(f32, bool)> = (0..SIDE * SIDE).map(|k| {
            let near = mesh.nearest_cell_from(shore.point(k), shore.cell);
            (coast.ground_m(mesh, shore.point(k), near), coast.h[near] <= 0.0)
        }).collect();
        let least = (SMALLEST_SEA * (0.5 * (SIDE - 1) as f32 * shore.cell_rad / shore.half).powi(2)) as usize;
        let mut kind: Vec<Ground> = ground.iter().map(|g| if g.0 > 0.0 { Ground::Land } else { Ground::Pool }).collect();
        let (mut seen, mut pools) = (vec![false; SIDE * SIDE], Vec::new());
        for start in 0..SIDE * SIDE {
            let mut pool = vec![start];
            if kind[start] == Ground::Land || std::mem::replace(&mut seen[start], true) {
                continue;
            }
            let mut at = 0;
            while at < pool.len() {
                for (nb, straight) in around(pool[at]) {
                    if straight && kind[nb] != Ground::Land && !std::mem::replace(&mut seen[nb], true) {
                        pool.push(nb);
                    }
                }
                at += 1;
            }
            pools.push(pool);
        }
        let touches = |p: &&Vec<usize>| p.iter().any(|&k| ground[k].1);
        let edge = |k: usize| [k % SIDE, k / SIDE].iter().any(|v| [0, SIDE - 1].contains(v));
        let mut seas: Vec<&Vec<usize>> = pools.iter().filter(|p| p.len() >= least || (touches(p) && p.iter().any(|&k| edge(k)))).collect();
        if seas.is_empty() && wide {
            seas.extend(pools.iter().filter(touches).max_by_key(|p| p.len()));
        }
        seas.into_iter().flatten().for_each(|&k| kind[k] = Ground::Sea);
        let (mut cost, mut next, mut heap) = (vec![f32::MAX; SIDE * SIDE], vec![u32::MAX; SIDE * SIDE], BinaryHeap::new());
        for k in (0..SIDE * SIDE).filter(|&k| kind[k] == Ground::Sea) {
            cost[k] = 0.0;
            heap.push(Reverse((0u32, k as u32)));
        }
        while let Some(Reverse((bits, k))) = heap.pop() {
            let k = k as usize;
            if f32::from_bits(bits) > cost[k] {
                continue;
            }
            for (nb, straight) in around(k) {
                let toll = match kind[nb] { Ground::Sea => continue, Ground::Pool => 5.0, _ => 1.0 + (ground[nb].0 / 80.0).min(3.0) };
                let through = cost[k] + toll * (0.7 + 0.6 * chance(shore.cell, nb)) * if straight { 1.0 } else { 1.414 };
                if through < cost[nb] {
                    (cost[nb], next[nb]) = (through, k as u32);
                    heap.push(Reverse((through.to_bits(), nb as u32)));
                }
            }
        }
        (kind, next)
    }

    #[test]
    fn shores_looked_at_in_part_are_the_same_as_whole() {
        let mesh = SphereMesh::generate(5).cut(world_core::sphere::FINE_CUTS);
        let coast = coast(&mesh);
        let mut ways = 0;
        // Around cells of the inland too, which only have a pond at most
        let inland = (0..mesh.cell_count()).filter(|&i| coast.h[i] > 0.0 && coast.h[i] < 30.0);
        for i in shores(&mesh, &coast).step_by(97).chain(inland.step_by(997)) {
            let near = plain(&Shore::within(&coast, &mesh, i, HALF[0], mesh.avg_edge_rad), false);
            let wide = !near.0.contains(&Ground::Sea);
            let (kind, next) = if wide { plain(&Shore::within(&coast, &mesh, i, HALF[1], mesh.avg_edge_rad), true) } else { near };
            for from in (0..SIDE * SIDE).step_by(271) {
                // Each time anew, for it to know nothing else
                let shore = Shore::around(&coast, &mesh, i);
                assert_eq!(shore.half > 2.0 * mesh.avg_edge_rad, wide);
                let mut plain = vec![from];
                while kind[plain[plain.len() - 1]] != Ground::Sea && next[plain[plain.len() - 1]] != u32::MAX {
                    plain.push(next[plain[plain.len() - 1]] as usize);
                }
                let plain = (kind[plain[plain.len() - 1]] == Ground::Sea).then_some(plain);
                ways += plain.is_some() as usize;
                assert_eq!(shore.downhill(from), plain, "from point {from} around cell {i}");
                if from == 0 {
                    let seen = &mut *shore.seen.borrow_mut();
                    (0..SIDE * SIDE).for_each(|k| assert_eq!(shore.kind(seen, k), kind[k], "point {k} around cell {i}"));
                }
            }
        }
        assert!(ways > 1000, "Only {ways} ways");
    }
}
