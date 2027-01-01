//! Where continental crust lies, and which part of it the sea covers.
//!
//! Continents are not plates: they are collages of old cratons and of the belts that weld them,
//! carried by plates which also bear ocean floor. Their crust covers more than the dry land (41 %
//! of the Earth for 29 % of land): the rest is their thinned margins, drowned as shelves. Far from
//! the margins, thick & light crust floats well above the sea, so inland seas are exceptions.

use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use world_core::math::Vec3;
use world_core::noise::Noise3D;
use world_core::{SphereMesh, WorldSeed};

/// Sea floor enclosed by continents fills with sediment & welds to them below this share of the
/// planet (~3 million km2 on Earth, a little more than the Mediterranean): failed rifts & remains
/// of closed oceans become basins, not seas.
pub const POCKET: f32 = 0.006;

/// Share of the planet made of continental crust, for a given share of dry land.
pub fn crust_share(land_fraction: f32) -> f32 {
    land_fraction + 0.38 * land_fraction * (1.0 - land_fraction)
}

/// One of the old blocks that make up a continent.
struct Block {
    center: Vec3,
    radius: f32,
}

/// Lays continents around `nuclei`, over `share` of the planet: `true` on continental crust.
pub fn lay_out(mesh: &SphereMesh, seed: WorldSeed, nuclei: &[Vec3], share: f32) -> Vec<bool> {
    let mut rng = seed.stage("continent_blocks");
    let shape = Noise3D::new(seed.stage_u64("continent_shape"));

    let mean_radius = (1.0 - 2.0 * share / nuclei.len().max(1) as f32).clamp(-1.0, 1.0).acos();
    let mut blocks = Vec::new();
    for &nucleus in nuclei {
        let radius = mean_radius * rng.range_f32(0.55, 1.10);
        blocks.push(Block { center: nucleus, radius });
        // Smaller cratons & terranes welded around it give the continent an irregular outline.
        let (east, north) = nucleus.tangent_basis();
        for _ in 0..2 + (rng.next_f32() * 3.0) as usize {
            let turn = rng.range_f32(0.0, std::f32::consts::TAU);
            let away = radius * rng.range_f32(0.65, 1.15);
            let center = nucleus * away.cos() + (east * turn.cos() + north * turn.sin()) * away.sin();
            blocks.push(Block { center: center.normalize(), radius: radius * rng.range_f32(0.40, 0.75) });
        }
    }

    // How deep inside a continent each cell lies, compared with the size of the blocks.
    let depth: Vec<f32> = mesh
        .positions
        .par_iter()
        .map(|&p| {
            let inside = blocks
                .iter()
                .map(|b| (b.radius - p.dot(b.center).clamp(-1.0, 1.0).acos()) / mean_radius)
                .fold(f32::NEG_INFINITY, f32::max);
            inside + 0.55 * shape.fbm(p, 6, 2.3, 2.05, 0.55)
        })
        .collect();
    let edge = *depth.clone().select_nth_unstable_by(((share * depth.len() as f32) as usize).min(depth.len() - 1), |a, b| b.total_cmp(a)).1;
    let mut continental: Vec<bool> = depth.iter().map(|&d| d > edge).collect();
    for i in small_patches(mesh, |i| continental[i] as u16, POCKET) {
        continental[i] = !continental[i];
    }
    continental
}

/// Cells of the patches of equal `kind` that cover less than `share` of the planet, in order.
pub fn small_patches(mesh: &SphereMesh, kind: impl Fn(usize) -> u16 + Sync, share: f32) -> Vec<usize> {
    let n = mesh.cell_count();
    let limit = (share * n as f32) as usize;
    // Each cell leads to one with a lower number in the same patch, down to the first of all: threads may shorten or
    // join these ways in any order.
    let next: Vec<AtomicU32> = (0..n as u32).into_par_iter().map(AtomicU32::new).collect();
    let to = |i: u32| next[i as usize].load(Relaxed);
    let first = |mut i: u32| loop {
        let (near, far) = (to(i), to(to(i)));
        if near == far {
            return far;
        }
        next[i as usize].store(far, Relaxed);
        i = far;
    };
    (0..n).into_par_iter().with_min_len(4096).for_each(|i| {
        for &nb in mesh.neighbors_of(i).iter().filter(|&&nb| (nb as usize) < i && kind(nb as usize) == kind(i)) {
            let (mut a, mut b) = (first(nb), first(i as u32));
            while a != b {
                let (low, high) = (a.min(b), a.max(b));
                if next[high as usize].compare_exchange(high, low, Relaxed, Relaxed).is_ok() {
                    break;
                }
                (a, b) = (low, first(high));
            }
        }
    });
    let firsts: Vec<u32> = (0..n as u32).into_par_iter().map(first).collect();
    let sizes: Vec<AtomicU32> = (0..n).into_par_iter().map(|_| AtomicU32::new(0)).collect();
    let small = |i: usize| (sizes[firsts[i] as usize].load(Relaxed) as usize) < limit;
    // Large ones need no exact count.
    (0..n).into_par_iter().filter(|&i| small(i)).for_each(|i| { sizes[firsts[i] as usize].fetch_add(1, Relaxed); });
    (0..n).into_par_iter().filter(|&i| small(i)).collect()
}

#[cfg(test)]
fn small_patches_one_by_one(mesh: &SphereMesh, kind: impl Fn(usize) -> u16, share: f32) -> Vec<usize> {
    let n = mesh.cell_count();
    let limit = (share * n as f32) as usize;
    let mut seen = vec![false; n];
    let (mut small, mut patch) = (Vec::new(), Vec::new());
    for start in 0..n {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        patch.clear();
        patch.push(start);
        let mut next = 0;
        while next < patch.len() {
            for &nb in mesh.neighbors_of(patch[next]) {
                let v = nb as usize;
                if !seen[v] && kind(v) == kind(start) {
                    seen[v] = true;
                    patch.push(v);
                }
            }
            next += 1;
        }
        if patch.len() < limit {
            small.extend_from_slice(&patch);
        }
    }
    small
}

/// Distance of each cell to the nearest one where `from` holds, in cells.
pub fn hops_from(mesh: &SphereMesh, from: impl Fn(usize) -> bool) -> Vec<f32> {
    let mut hops: Vec<f32> = (0..mesh.cell_count()).map(|i| if from(i) { 0.0 } else { f32::INFINITY }).collect();
    // The others lead nowhere.
    let edge = |&i: &usize| hops[i] == 0.0 && mesh.neighbors_of(i).iter().any(|&nb| hops[nb as usize] > 0.0);
    let mut queue: VecDeque<usize> = (0..hops.len()).filter(edge).collect();
    while let Some(i) = queue.pop_front() {
        for &nb in mesh.neighbors_of(i) {
            if hops[nb as usize] == f32::INFINITY {
                hops[nb as usize] = hops[i] + 1.0;
                queue.push_back(nb as usize);
            }
        }
    }
    hops
}

/// Level the ocean must reach to flood each cell: the lowest pass on the way from the ocean floor,
/// or the ground itself. A hollow of a continent stays dry until the sea can flow into it.
pub fn flood_levels(mesh: &SphereMesh, elevation_m: &[f32], continental: &[bool]) -> Vec<f32> {
    // Order of f32 as integers, for the heap.
    let key = |v: f32| (v * 64.0) as i64;
    let mut level = vec![f32::INFINITY; elevation_m.len()];
    let mut heap = BinaryHeap::new();
    for i in (0..level.len()).filter(|&i| !continental[i]) {
        level[i] = elevation_m[i];
        // The middle of an ocean leads nowhere.
        if mesh.neighbors_of(i).iter().any(|&nb| continental[nb as usize]) {
            heap.push(Reverse((key(level[i]), i)));
        }
    }
    if continental.iter().all(|&c| c) {
        return elevation_m.to_vec();
    }
    while let Some(Reverse((k, i))) = heap.pop() {
        if k > key(level[i]) {
            continue;
        }
        for &nb in mesh.neighbors_of(i) {
            let v = nb as usize;
            let reached = level[i].max(elevation_m[v]);
            if reached < level[v] {
                level[v] = reached;
                heap.push(Reverse((key(reached), v)));
            }
        }
    }
    level
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tectonics::{run_elevation_phase1, run_tectonics_phase1};
    use world_core::WorldParams;

    #[test]
    fn inland_seas_are_exceptions() {
        let mesh = SphereMesh::generate(6);
        let n = mesh.cell_count();
        let (mut seas, mut lands) = (0, 0);
        for seed in ["terra-001", "monde-7", "aethel", "zephyr", "alpha", "orion"] {
            for drift_myr in [0.0, 80.0, 250.0] {
                let mut params = WorldParams::from_preset("terrestre", seed);
                params.tectonics.drift_myr = drift_myr;
                let world_seed = WorldSeed::from_str(seed);
                let tec = run_tectonics_phase1(&mesh, world_seed, &params);
                let h = run_elevation_phase1(&mesh, world_seed, &params, &tec).elevation_m;

                let crust = (0..n).filter(|&i| tec.is_continental[i]).count() as f32 / n as f32;
                assert!((crust - crust_share(0.30)).abs() < 0.02, "{seed}, {drift_myr} Ma: crust {crust}");
                let land = h.iter().filter(|&&e| e > 0.0).count();
                assert!((land as f32 / n as f32 - 0.30).abs() < 0.02, "{seed}, {drift_myr} Ma: {land} cells of land");

                // Far from its margins, a continent stays dry.
                let margin = hops_from(&mesh, |i| !tec.is_continental[i]);
                let heart: Vec<usize> = (0..n).filter(|&i| tec.is_continental[i] && margin[i] > 8.0).collect();
                let drowned = heart.iter().filter(|&&i| h[i] <= 0.0).count() as f32 / heart.len() as f32;
                assert!(drowned < 0.05, "{seed}, {drift_myr} Ma: {drowned} of the interior is under the sea");

                // Seas cut off from the ocean, which covers more than half of the sea.
                seas += small_patches(&mesh, |i| (h[i] <= 0.0) as u16, 0.3).iter().filter(|&&i| h[i] <= 0.0).count();
                lands += land;
            }
        }
        assert!((seas as f32) < 0.03 * lands as f32, "{seas} cells of inland seas for {lands} of land");
    }

    #[test]
    fn patches_are_found_from_all_threads() {
        let mesh = SphereMesh::generate(6);
        let noise = Noise3D::new(7);
        for (freq, share) in [(3.0, 0.01), (20.0, 0.001), (90.0, 0.0002), (0.1, 0.5)] {
            let kind = |i: usize| (4.0 * noise.fbm(mesh.positions[i], 3, freq, 2.0, 0.5) + 4.0) as u16;
            let mut plain = small_patches_one_by_one(&mesh, kind, share);
            plain.sort_unstable();
            assert!(small_patches(&mesh, kind, share) == plain && (freq < 1.0 || !plain.is_empty()), "{freq}");
        }
    }

    #[test]
    fn hollows_out_of_reach_of_the_sea_stay_dry() {
        let mesh = SphereMesh::generate(4);
        // A continent around the first cell, with a hollow in its middle.
        let hops = hops_from(&mesh, |i| i == 0);
        let height: Vec<f32> = hops.iter().map(|&d| if d < 3.0 { -200.0 } else if d < 8.0 { 300.0 } else { -4000.0 }).collect();
        let continental: Vec<bool> = hops.iter().map(|&d| d < 9.0).collect();
        let level = flood_levels(&mesh, &height, &continental);
        assert_eq!(level[0], 300.0);
        assert!((0..level.len()).all(|i| hops[i] < 8.0 || level[i] == -4000.0));
    }
}
