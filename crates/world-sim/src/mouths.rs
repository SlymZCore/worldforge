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

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use crate::ponds::Ponds;
use crate::pools::Pools;
use crate::refine::{held_freq, regional_drops, BROAD_RAD};
use rayon::prelude::*;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::{Hand, SphereMesh, Touch, WorldParams, WorldSeed};

/// How much a region rolls, in `[0, 1]`: wide expanses without any slope at the scale of the
/// simulation stay flat in detail too. `drop_m` is the largest drop to a neighboring cell.
#[inline]
pub fn rolling(drop_m: f32) -> f32 {
    0.10 + 0.90 * smoothstep(60.0, 550.0, drop_m)
}

/// Height (m) of the noise that makes gulfs, bays & capes, for an altitude `base_m` of the
/// simulation and its largest drop around.
#[inline]
pub fn gulf_m(base_m: f32, drop_m: f32, rough: f32) -> f32 {
    let band = 1.0 - smoothstep(650.0, 2800.0, base_m.abs());
    ((320.0 * rough + 420.0 * band) * rolling(drop_m)).min(near_sea_m(base_m, drop_m))
}

/// The same for coves, spits & islets, at the altitude `elev_m` that gulfs leave.
#[inline]
pub fn cove_m(elev_m: f32, base_m: f32, drop_m: f32, rough: f32) -> f32 {
    let weight = (1.0 - smoothstep(40.0, 620.0, elev_m.abs())) * rolling(drop_m).max(1.0 - smoothstep(10.0, 90.0, elev_m.abs()));
    (110.0 * weight * (0.45 + 0.55 * rough)).min(0.5 * near_sea_m(base_m, drop_m))
}

/// On flat shores a few meters would move the sea by hundreds of km: noise follows the local relief.
#[inline]
fn near_sea_m(base_m: f32, drop_m: f32) -> f32 {
    1.2 * drop_m + 0.6 * base_m.abs()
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
pub fn shore_slope(base_m: f32, elev_m: f32, drop_m: f32, rough: f32, cell_rad: f32) -> f32 {
    (drop_m / cell_rad.max(BROAD_RAD)).hypot(24.0 * gulf_m(base_m, drop_m, rough)).hypot(75.0 * cove_m(elev_m, base_m, drop_m, rough))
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
            let h = self.h[i] - self.lifts.get(i).copied().unwrap_or(0.0);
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
            octaves(GULFS, |f| 1.0 - held_share(f, self.held), |f| self.gulfs.sample(dir * f))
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
        let noise = |f: f32| self.coves.fbm_fine(at, 1, f64::from(f), 2.0, 0.5);
        let jut = octaves(COVES, |_| 1.0, noise);
        (jut, if self.held > 0.0 { octaves(COVES, |f| 1.0 - held_share(f, self.held), noise) } else { jut })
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
        // Far from any coast there is none at all, not even at the bottom of a pit dug by hand.
        let inland = if base_m.max(natural_m) > 0.0 { 1.0 - smoothstep(0.0, 0.05, sea) } else { 0.0 };
        let elev_m = elev_m + (3.0 - elev_m).max(0.0) * inland;
        // The whole hollow rises towards the altitude of the region, or rivers would have to climb out of it; low
        // hills stand where it was deepest: flats a hand above the sea would look like a beach.
        let level = (3.0 + 0.30 * (3.0 - elev_m).clamp(0.0, 120.0)).max(0.7 * base_m.min(600.0));
        if sea <= 0.0 || elev_m >= level {
            return elev_m;
        }
        elev_m + (level - elev_m) * self.pools.raise_at(dir)
    }
}

/// Points on a side of a [`Shore`], and its half-width in cells: the second one serves where noise
/// has pushed the sea far away.
const SIDE: usize = 44;
const HALF: [f32; 2] = [1.2, 2.6];
/// Smallest stretch of water that counts as the sea, in cells squared (~450 km2): rivers go past
/// smaller ones.
const SMALLEST_SEA: f32 = 0.125;
/// Straight stretch of water that no lagoon has, in cells (~4 km).
const WIDE_WATER: f32 = 0.07;
/// Step along courses & rays, in cells (~600 m).
const STRIDE: f32 = 0.010;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ground {
    Land,
    /// Low ground cut off from the sea: rivers fill it.
    Pool,
    Sea,
}

/// Land & sea around a river mouth, with the way from every point down to the sea.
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
    kind: Vec<Ground>,
    next: Vec<u32>,
}

impl<'a> Shore<'a> {
    pub fn around(coast: &'a Coast, mesh: &'a SphereMesh, cell: usize) -> Self {
        Self::as_wide(coast, mesh, cell, mesh.avg_edge_rad)
    }

    /// The same as wide as around a cell of `cell_rad`.
    pub fn as_wide(coast: &'a Coast, mesh: &'a SphereMesh, cell: usize, cell_rad: f32) -> Self {
        let near = Self::within(coast, mesh, cell, HALF[0], cell_rad);
        if near.kind.contains(&Ground::Sea) { near } else { Self::within(coast, mesh, cell, HALF[1], cell_rad) }
    }

    fn within(coast: &'a Coast, mesh: &'a SphereMesh, cell: usize, half: f32, cell_rad: f32) -> Self {
        let center = mesh.positions[cell];
        let (east, north) = center.tangent_basis();
        let mut out = Self { coast, mesh, cell, cell_rad, half: half * cell_rad, center, east, north, kind: Vec::new(), next: vec![u32::MAX; SIDE * SIDE] };
        let ground: Vec<(f32, bool)> = (0..SIDE * SIDE)
            .map(|k| {
                let dir = out.point(k);
                let near = mesh.nearest_cell_from(dir, cell);
                (coast.ground_m(mesh, dir, near), coast.h[near] <= 0.0)
            })
            .collect();

        // Wide stretches of water are the sea, and so is what goes on out of the grid from a sea cell.
        let least = (SMALLEST_SEA * (0.5 * (SIDE - 1) as f32 * cell_rad / out.half).powi(2)) as usize;
        let edge = |k: usize| [k % SIDE, k / SIDE].iter().any(|v| [0, SIDE - 1].contains(v));
        let mut pools: Vec<Vec<usize>> = Vec::new();
        out.kind = ground.iter().map(|g| if g.0 > 0.0 { Ground::Land } else { Ground::Pool }).collect();
        let mut seen = vec![false; SIDE * SIDE];
        for start in 0..SIDE * SIDE {
            if seen[start] || out.kind[start] == Ground::Land {
                continue;
            }
            seen[start] = true;
            let (mut pool, mut at) = (vec![start], 0);
            while at < pool.len() {
                for (nb, straight) in around(pool[at]) {
                    if straight && !seen[nb] && out.kind[nb] != Ground::Land {
                        seen[nb] = true;
                        pool.push(nb);
                    }
                }
                at += 1;
            }
            pools.push(pool);
        }
        let touches = |pool: &Vec<usize>| pool.iter().any(|&k| ground[k].1);
        let mut seas: Vec<&Vec<usize>> = pools.iter().filter(|p| p.len() >= least || (touches(p) && p.iter().any(|&k| edge(k)))).collect();
        if seas.is_empty() && half == HALF[1] {
            // Better a pond than nothing.
            seas.extend(pools.iter().filter(|p| touches(p)).max_by_key(|p| p.len()));
        }
        seas.into_iter().flatten().for_each(|&k| out.kind[k] = Ground::Sea);

        // Shortest ways from the sea up: they avoid heights & pools, and chance makes them wind.
        let mut cost = vec![f32::MAX; SIDE * SIDE];
        let mut heap = BinaryHeap::new();
        for k in (0..SIDE * SIDE).filter(|&k| out.kind[k] == Ground::Sea) {
            cost[k] = 0.0;
            heap.push(Reverse((0u32, k as u32)));
        }
        while let Some(Reverse((bits, k))) = heap.pop() {
            let k = k as usize;
            if f32::from_bits(bits) > cost[k] {
                continue;
            }
            for (nb, straight) in around(k) {
                let toll = match out.kind[nb] {
                    Ground::Sea => continue,
                    Ground::Pool => 5.0,
                    Ground::Land => 1.0 + (ground[nb].0 / 80.0).min(3.0),
                };
                let through = cost[k] + toll * (0.7 + 0.6 * chance(cell, nb)) * if straight { 1.0 } else { 1.414 };
                if through < cost[nb] {
                    cost[nb] = through;
                    out.next[nb] = k as u32;
                    heap.push(Reverse((through.to_bits(), nb as u32)));
                }
            }
        }
        out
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

    /// True in the sea, false on land & in pools.
    pub fn is_sea(&self, dir: Vec3) -> bool {
        if self.ground_m(dir) > 0.0 {
            return false;
        }
        let Some((x, y)) = self.locate(dir) else { return true };
        let k = y as usize * SIDE + x as usize;
        let near = [k, k + 1, k + SIDE, k + SIDE + 1].map(|k| (self.kind[k] == Ground::Sea).then(|| self.point(k) - dir));
        if near.iter().all(Option::is_none) {
            return false;
        }
        // Nor is a lagoon the sea because a point of the grid nearby is: water must lead there, or go on for a while.
        let open = |to: Vec3| (1..=7).all(|j| self.ground_m((dir + to * (j as f32 / 7.0)).normalize()) <= 0.0);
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
        let mut k = (y.round() as usize) * SIDE + x.round() as usize;
        while self.kind[k] != Ground::Sea {
            let p = self.point(k);
            if (p - from).length() > 1.2 * step {
                line.push(p);
            }
            if self.next[k] == u32::MAX {
                return None;
            }
            k = self.next[k] as usize;
        }
        line.push(self.point(k));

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
            for j in 1..=steps {
                let p = (pair[0] + (pair[1] - pair[0]) * (j as f32 / steps as f32)).normalize();
                if self.is_sea(p) {
                    let (mut land, mut sea) = (out[out.len() - 1], p);
                    for _ in 0..6 {
                        let mid = (land + sea).normalize();
                        if self.is_sea(mid) { sea = mid } else { land = mid }
                    }
                    out.push(sea);
                    return Some(out);
                }
                out.push(p);
            }
        }
        // The shore is finer than the grid: the last point is as good as any.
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
