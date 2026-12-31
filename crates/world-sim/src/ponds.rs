//! Lakes in the hollows that the brush digs. Cells only know the larger ones, see `lakes`; the others are filled here up
//! to their brim, on a grid as fine as the brush: where the ground is lowest, or where the bed of a river leaves. Brooks
//! come after them, and take them for ground. Those that the brush paints lie wherever it wants, even in a desert.

use crate::lakes::LakeSample;
use crate::rivers::{brook_pixel, RiverNetwork};
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::{Hand, SphereMesh};

/// Wider hollows than this many cells are those of `lakes`.
const WIDEST: f32 = 2.5;
/// Points of the grid across the radius of a brush, and at most along a side.
/// shortcut: past that many, long narrow ditches are seen in patches; cut their strokes into several grids if it shows.
const FINENESS: f32 = 8.0;
const MOST: usize = 400;
/// Shallower hollows stay dry (m).
const LEAST_M: f32 = 4.0;
const DRY: f32 = f32::MIN;

/// Square grid on the ground around one hollow, or several that touch each other.
#[derive(Clone, Debug)]
struct Pond {
    mid: Vec3,
    east: Vec3,
    north: Vec3,
    /// Half-width (radians)
    half: f32,
    side: usize,
    /// Altitude of the water, or `DRY`.
    level_m: Vec<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct Ponds {
    dug: Vec<Pond>,
    painted: Vec<Pond>,
}

/// Strokes that touch each other: middle & radius of the ball around each one, and radius of its brush.
fn groups(strokes: impl Iterator<Item = (Vec3, f32, f32)>) -> Vec<Vec<(Vec3, f32, f32)>> {
    let mut groups: Vec<Vec<(Vec3, f32, f32)>> = Vec::new();
    for s in strokes {
        let touches = |g: &Vec<(Vec3, f32, f32)>| g.iter().any(|o| (o.0 - s.0).length() < o.1 + s.1);
        let (near, far): (Vec<_>, Vec<_>) = groups.into_iter().partition(touches);
        groups = far;
        groups.push(near.into_iter().flatten().chain([s]).collect());
    }
    groups
}

impl Ponds {
    /// `fed` tells whether enough water comes to a cell.
    pub fn of(mesh: &SphereMesh, rivers: &RiverNetwork, fed: impl Fn(usize) -> bool + Sync) -> Self {
        let hand = &rivers.coast.hand;
        let digs = groups(hand.digs().filter(|d| d.2 < WIDEST * mesh.avg_edge_rad));
        Self { dug: digs.par_iter().filter_map(|g| Pond::fill(mesh, rivers, g, &fed)).collect(), ..Self::painted(mesh, rivers, hand) }
    }

    /// Only the lakes painted by `hand`, which rivers may have yet to follow.
    pub fn painted(mesh: &SphereMesh, rivers: &RiverNetwork, hand: &Hand) -> Self {
        Self { dug: Vec::new(), painted: groups(hand.lakes()).par_iter().map(|g| Pond::paint(mesh, rivers, hand, g)).collect() }
    }

    /// Lake at `dir`, if one is close. `ground_m` is the altitude there before rivers & lakes, and `painted` what the brush
    /// has left of a lake, see `Touch::lake`.
    #[inline]
    pub fn sample(&self, dir: Vec3, ground_m: f32, painted: f32) -> Option<LakeSample> {
        if painted > 0.0 {
            if let Some((level_m, _)) = self.painted.iter().find_map(|p| p.level(dir)) {
                let depth = (2.0 * painted - 1.0).clamp(0.0, 1.0);
                return Some(LakeSample { water: painted > 0.5, shore: smoothstep(0.1, 0.5, painted), level_m, closed: false, depth });
            }
        }
        self.dug.iter().find_map(|p| p.sample(dir, ground_m))
    }
}

impl Pond {
    /// Grid around some strokes, still dry, and the direction of its points.
    fn around(strokes: &[(Vec3, f32, f32)]) -> (Self, impl Fn(usize) -> Vec3) {
        let mid = (strokes.iter().fold(Vec3::ZERO, |sum, d| sum + d.0) * (1.0 / strokes.len() as f32)).normalize();
        let half = 1.15 * strokes.iter().map(|d| (d.0 - mid).length() + d.1).fold(0.0, f32::max);
        let finest = strokes.iter().map(|d| d.2).fold(f32::MAX, f32::min) / FINENESS;
        let side = ((2.0 * half / finest) as usize + 2).min(MOST);
        let (east, north) = mid.tangent_basis();
        let dir_of = move |k: usize| {
            let at = |v: usize| (2.0 * v as f32 / (side - 1) as f32 - 1.0) * half;
            (mid + east * at(k % side) + north * at(k / side)).normalize()
        };
        (Self { mid, east, north, half, side, level_m: vec![DRY; side * side] }, dir_of)
    }

    fn beside(side: usize, k: usize) -> impl Iterator<Item = usize> {
        let (x, y) = (k % side, k / side);
        [(x > 0).then(|| k - 1), (x + 1 < side).then(|| k + 1), (y > 0).then(|| k - side), (y + 1 < side).then(|| k + side)].into_iter().flatten()
    }

    /// Lakes painted on the ground: each lies level with the lowest places of its shores, so that it needs no dam.
    fn paint(mesh: &SphereMesh, rivers: &RiverNetwork, hand: &Hand, strokes: &[(Vec3, f32, f32)]) -> Self {
        let (mut out, dir_of) = Self::around(strokes);
        let (coast, side, near) = (&rivers.coast, out.side, mesh.nearest_cell(out.mid));
        let pixel_rad = (2.0 * out.half / (side - 1) as f32).max(brook_pixel(mesh.avg_edge_rad));
        // Ground of the points under the brush, unless they lie in the sea
        let ground: Vec<Option<f32>> = (0..side * side).into_par_iter().map(|k| {
            let dir = dir_of(k);
            let now = hand.at([dir.x, dir.y, dir.z].map(f64::from), 1.0 / pixel_rad);
            if now.lake <= 0.02 {
                return None;
            }
            let ground_m = coast.bare_m(mesh, dir, near) + now.lift_m - coast.touch(dir).lift_m;
            let river = rivers.sample(mesh, &coast.meander, dir, mesh.nearest_cell_from(dir, near), pixel_rad, 0.85 / pixel_rad);
            (ground_m > 0.0).then(|| lerp(ground_m, river.bed_m.min(ground_m), river.channel).max(1.0))
        }).collect();
        for start in 0..side * side {
            if ground[start].is_none() || out.level_m[start] != DRY {
                continue;
            }
            out.level_m[start] = 0.0;
            let (mut lake, mut at) = (vec![start], 0);
            while at < lake.len() {
                for nb in Self::beside(side, lake[at]) {
                    if ground[nb].is_some() && out.level_m[nb] == DRY {
                        out.level_m[nb] = 0.0;
                        lake.push(nb);
                    }
                }
                at += 1;
            }
            let mut heights: Vec<f32> = lake.iter().filter_map(|&k| ground[k]).collect();
            // A lone ravine does not drain it.
            let low = heights.len() / 20;
            let level_m = *heights.select_nth_unstable_by(low, f32::total_cmp).1;
            lake.iter().for_each(|&k| out.level_m[k] = level_m);
        }
        // Its edge falls between two points.
        let known = out.level_m.clone();
        for k in (0..side * side).filter(|&k| known[k] == DRY) {
            out.level_m[k] = Self::beside(side, k).map(|nb| known[nb]).fold(DRY, f32::max);
        }
        out
    }

    fn fill(mesh: &SphereMesh, rivers: &RiverNetwork, digs: &[(Vec3, f32, f32)], fed: &impl Fn(usize) -> bool) -> Option<Self> {
        let (mut out, dir_of) = Self::around(digs);
        let (half, side, near) = (out.half, out.side, mesh.nearest_cell(out.mid));
        let (coast, pixel_rad) = (&rivers.coast, (2.0 * half / (side - 1) as f32).max(brook_pixel(mesh.avg_edge_rad)));
        let ground: Vec<(f32, bool)> = (0..side * side).into_par_iter().map(|k| {
            let dir = dir_of(k);
            // As drawn: valleys go down to their rivers.
            let ground_m = coast.ground_m(mesh, dir, near);
            let river = rivers.sample(mesh, &coast.meander, dir, mesh.nearest_cell_from(dir, near), pixel_rad, 0.85 / pixel_rad);
            let carved_m = lerp(river.walls.hold(ground_m).min(ground_m), river.bed_m.min(ground_m), river.channel);
            (if ground_m > 0.0 { carved_m.max(0.5) } else { ground_m }, coast.touch(dir).lift_m < -1.0)
        }).collect();

        // Water rises from the edges & the sea inwards: whatever lies lower than its way out is filled up to there.
        let mut full = vec![f32::MAX; side * side];
        let mut rising = BinaryHeap::new();
        let key = |m: f32| Reverse((m.max(0.0) * 100.0) as u32);
        for k in 0..side * side {
            if ground[k].0 <= 0.0 || [k % side, k / side].iter().any(|&v| v == 0 || v == side - 1) {
                full[k] = ground[k].0;
                rising.push((key(full[k]), k));
            }
        }
        let beside = |k: usize| Self::beside(side, k);
        while let Some((_, k)) = rising.pop() {
            for nb in beside(k) {
                if full[nb] == f32::MAX {
                    full[nb] = ground[nb].0.max(full[k]);
                    rising.push((key(full[nb]), nb));
                }
            }
        }

        // Only the hollows that the brush had a part in, and deep enough
        let wet = |k: usize| full[k] > ground[k].0 + 0.01;
        let mut seen = vec![false; side * side];
        for start in 0..side * side {
            if seen[start] || !wet(start) {
                continue;
            }
            seen[start] = true;
            let (mut pool, mut at) = (vec![start], 0);
            while at < pool.len() {
                for nb in beside(pool[at]) {
                    if wet(nb) && !std::mem::replace(&mut seen[nb], true) {
                        pool.push(nb);
                    }
                }
                at += 1;
            }
            let deep_m = pool.iter().map(|&k| full[k] - ground[k].0).fold(0.0, f32::max);
            let lowest = *pool.iter().min_by(|&&a, &&b| ground[a].0.total_cmp(&ground[b].0)).unwrap();
            if deep_m > LEAST_M && pool.iter().any(|&k| ground[k].1) && fed(mesh.nearest_cell_from(dir_of(lowest), near)) {
                // Its way out has worn the brim, and the maps draw valleys between the hills around.
                let level_m = full[start] - (0.25 * deep_m).clamp(0.5, 20.0);
                pool.iter().filter(|&&k| level_m > ground[k].0).for_each(|&k| out.level_m[k] = level_m);
            }
        }
        out.level_m.iter().any(|&l| l != DRY).then_some(out)
    }

    /// Altitude of the water around `dir`, and the share of the points there that are under it.
    #[inline]
    fn level(&self, dir: Vec3) -> Option<(f32, f32)> {
        let d = dir - self.mid;
        let at = |v: f32| (v / self.half + 1.0) * 0.5 * (self.side - 1) as f32;
        let (x, y) = (at(d.dot(self.east)), at(d.dot(self.north)));
        let last = (self.side - 1) as f32;
        if !(x >= 0.0 && y >= 0.0 && x < last && y < last) || d.dot(self.mid) < -0.5 {
            return None;
        }
        let (i, j) = (x as usize, y as usize);
        let (fx, fy) = (x - i as f32, y - j as f32);
        let (mut level_m, mut wet) = (DRY, 0.0f32);
        for (k, w) in [(0, (1.0 - fx) * (1.0 - fy)), (1, fx * (1.0 - fy)), (self.side, (1.0 - fx) * fy), (self.side + 1, fx * fy)] {
            let l = self.level_m[j * self.side + i + k];
            if l != DRY {
                level_m = level_m.max(l);
                wet += w;
            }
        }
        (level_m != DRY).then_some((level_m, wet))
    }

    #[inline]
    fn sample(&self, dir: Vec3, ground_m: f32) -> Option<LakeSample> {
        let (level_m, wet) = self.level(dir)?;
        let deep_m = level_m - ground_m;
        Some(LakeSample {
            water: deep_m > 0.0 && wet > 0.25,
            shore: smoothstep(-10.0, 0.0, deep_m) * smoothstep(0.0, 0.25, wet),
            level_m,
            closed: false,
            depth: (deep_m / 25.0).clamp(0.0, 1.0),
        })
    }
}
