//! Sea water that the drawn coast cuts off from the ocean.
//!
//! The simulation only knows land & sea cells; the coast of the maps winds between them (see `mouths`). A strait one
//! cell wide can end up closed there, and hollows of the noise can lie below the sea behind the shore: salt water &
//! corals would stand in the middle of the land. This finds such waters, on a grid finer than the cells.

use crate::mouths::Coast;
use rayon::prelude::*;
use world_core::math::{smoothstep, Vec3};
use world_core::{SphereMesh, WorldParams};

/// Points of the grid across a cell, at the middle of the faces of the cube (they are denser elsewhere).
const FINENESS: f32 = 5.0;
/// Wider waters are seas of their own, even without a strait (share of the planet; ~250 000 km2 on Earth).
const OWN_SEA: f32 = 0.0005;
/// Bar of sand & mud that closes a former gulf, and the floor behind it (m).
const BAR_M: f32 = 24.0;
const FLOOR_M: f32 = 3.0;

/// Mark of the water of lagoons, among the shares of `Pools::raise`.
const LAGOON: u8 = 255;
const FULL: u8 = 254;
/// How far around a hollow the ground is raised with it, in points of the grid.
const BRIM: u8 = 4;

/// Square grid on the six faces of a cube around the planet.
#[derive(Clone, Copy, Debug)]
struct Grid {
    side: usize,
}

impl Grid {
    fn of(mesh: &SphereMesh) -> Self {
        Self { side: (2.0 * FINENESS / mesh.avg_edge_rad).ceil() as usize }
    }

    fn len(self) -> usize {
        6 * self.side * self.side
    }

    /// Point `(x, y)` of a face; those just outside it lie on the next one.
    fn dir(self, face: usize, x: i32, y: i32) -> Vec3 {
        let at = |v: i32| (2 * v + 1) as f32 / self.side as f32 - 1.0;
        let (u, v) = (at(x), at(y));
        match face {
            0 => Vec3::new(1.0, u, v),
            1 => Vec3::new(-1.0, u, v),
            2 => Vec3::new(u, 1.0, v),
            3 => Vec3::new(u, -1.0, v),
            4 => Vec3::new(u, v, 1.0),
            _ => Vec3::new(u, v, -1.0),
        }
        .normalize()
    }

    /// Face & position on it, in points.
    #[inline]
    fn locate(self, d: Vec3) -> (usize, f32, f32) {
        let (x, y, z) = (d.x.abs(), d.y.abs(), d.z.abs());
        let (face, u, v, w) = if x >= y && x >= z {
            ((d.x < 0.0) as usize, d.y, d.z, x)
        } else if y >= z {
            (2 + (d.y < 0.0) as usize, d.x, d.z, y)
        } else {
            (4 + (d.z < 0.0) as usize, d.x, d.y, z)
        };
        let at = |v: f32| ((v / w + 1.0) * 0.5 * self.side as f32 - 0.5).clamp(0.0, (self.side - 1) as f32);
        (face, at(u), at(v))
    }

    fn at(self, face: usize, x: usize, y: usize) -> usize {
        (face * self.side + y) * self.side + x
    }

    /// The point `(dx, dy)` further, maybe on another face.
    fn beside(self, k: usize, (dx, dy): (i32, i32)) -> usize {
        let (face, y, x) = (k / (self.side * self.side), k / self.side % self.side, k % self.side);
        let (x, y) = (x as i32 + dx, y as i32 + dy);
        let inside = 0..self.side as i32;
        if inside.contains(&x) && inside.contains(&y) {
            return self.at(face, x as usize, y as usize);
        }
        let (face, x, y) = self.locate(self.dir(face, x, y));
        self.at(face, x.round() as usize, y.round() as usize)
    }

    /// Share of the planet around a point.
    fn area(self, k: usize) -> f32 {
        let at = |v: usize| (2 * v + 1) as f32 / self.side as f32 - 1.0;
        let (u, v) = (at(k % self.side), at(k / self.side % self.side));
        (1.0 + u * u + v * v).powf(-1.5) / (std::f32::consts::PI * (self.side * self.side) as f32)
    }
}

const AROUND: [(i32, i32); 8] = [(1, 0), (0, 1), (1, 1), (-1, 1), (-1, 0), (0, -1), (-1, -1), (1, -1)];

/// Waters cut off from the ocean.
struct Found {
    grid: Grid,
    /// Whether each point of the grid lies in such waters, and in any.
    pool: Vec<bool>,
    wet: Vec<bool>,
    /// Cell of each point.
    near: Vec<u32>,
    /// Pool in which each sea cell lies, if it has no other water: one of its points, or `u32::MAX`.
    pool_of: Vec<u32>,
}

/// First point of the water that `k` belongs to, shortening the way there.
fn root(parent: &mut [u32], mut k: u32) -> u32 {
    while parent[k as usize] != k {
        parent[k as usize] = parent[parent[k as usize] as usize];
        k = parent[k as usize];
    }
    k
}

fn find(mesh: &SphereMesh, h: &[f32], coast: &Coast) -> Found {
    let grid = Grid::of(mesh);
    let side = grid.side;
    let mixed: Vec<bool> = (0..h.len())
        .into_par_iter()
        .map(|i| mesh.neighbors_of(i).iter().any(|&nb| (h[nb as usize] > 0.0) != (h[i] > 0.0)))
        .collect();
    let (wet, near): (Vec<bool>, Vec<u32>) = (0..6 * side)
        .into_par_iter()
        .flat_map_iter(|row| {
            let (face, y) = (row / side, (row % side) as i32);
            let mut near = mesh.nearest_cell(grid.dir(face, 0, y));
            let mixed = &mixed;
            (0..side as i32).map(move |x| {
                let dir = grid.dir(face, x, y);
                near = mesh.nearest_cell_from(dir, near);
                (if mixed[near] { coast.ground_m(mesh, dir, near) <= 0.0 } else { h[near] <= 0.0 }, near as u32)
            })
        })
        .unzip();

    // Joins each point of water to those next to it; the smallest index stands for the whole.
    let mut parent: Vec<u32> = (0..grid.len() as u32).collect();
    for k in (0..grid.len()).filter(|&k| wet[k]) {
        let (x, y) = (k % side, k / side % side);
        // Half of the ways are enough, but on the edges of a face.
        let edge = x == 0 || y == 0 || x == side - 1 || y == side - 1;
        for &way in &AROUND[..if edge { 8 } else { 4 }] {
            let to = grid.beside(k, way);
            if wet[to] {
                let (a, b) = (root(&mut parent, k as u32), root(&mut parent, to as u32));
                parent[a.max(b) as usize] = a.min(b);
            }
        }
    }
    let mut area = vec![0.0f32; grid.len()];
    let roots: Vec<u32> = (0..grid.len()).map(|k| if wet[k] { root(&mut parent, k as u32) } else { u32::MAX }).collect();
    for (k, &r) in roots.iter().enumerate().filter(|(_, &r)| r != u32::MAX) {
        area[r as usize] += grid.area(k);
    }
    let pool: Vec<bool> = roots.iter().map(|&r| r != u32::MAX && area[r as usize] < OWN_SEA).collect();

    let mut pool_of = vec![u32::MAX; h.len()];
    let mut open = vec![false; h.len()];
    for k in (0..grid.len()).filter(|&k| wet[k] && h[near[k] as usize] <= 0.0) {
        let i = near[k] as usize;
        if pool[k] {
            pool_of[i] = roots[k];
        } else {
            open[i] = true;
        }
    }
    for i in (0..h.len()).filter(|&i| open[i]) {
        pool_of[i] = u32::MAX;
    }
    Found { grid, pool, wet, near, pool_of }
}

/// Turns the gulfs that the drawn coast cuts off from the sea into low country: rivers fill them behind a bar of sand,
/// and `lakes` leaves water in the largest ones.
pub fn close_gulfs(mesh: &SphereMesh, params: &WorldParams, h: &mut [f32]) {
    // Closing one moves the coast around a little.
    for _ in 0..2 {
        let found = find(mesh, h, &Coast::new(mesh, h, params));
        let shut = |i: usize| found.pool_of[i] != u32::MAX;
        let closed: Vec<(usize, f32)> = (0..h.len())
            .filter(|&i| shut(i))
            .map(|i| {
                let bar = mesh.neighbors_of(i).iter().any(|&nb| h[nb as usize] <= 0.0 && !shut(nb as usize));
                // Floors keep a trace of their relief, so that water knows where to go.
                (i, if bar { BAR_M } else { FLOOR_M + 2.0 * (h[i] / 150.0).exp() })
            })
            .collect();
        if closed.is_empty() {
            break;
        }
        for (i, m) in closed {
            h[i] = m;
        }
    }
}

/// What is left of the waters cut off from the sea, once the relief is final.
#[derive(Clone, Debug)]
pub struct Pools {
    grid: Grid,
    /// How much the ground must be raised above the sea, up to `FULL`, or `LAGOON` in waters that stay; empty if
    /// nowhere.
    raise: Vec<u8>,
    /// Sea cells whose water does not reach the ocean: lagoons, without corals.
    pub lagoon: Vec<bool>,
}

impl Pools {
    pub fn none(mesh: &SphereMesh) -> Self {
        Self { grid: Grid::of(mesh), raise: Vec::new(), lagoon: vec![false; mesh.cell_count()] }
    }

    pub fn of(mesh: &SphereMesh, h: &[f32], coast: &Coast) -> Self {
        let Found { grid, pool, wet, near, pool_of } = find(mesh, h, coast);
        let lagoon: Vec<bool> = pool_of.iter().map(|&p| p != u32::MAX).collect();
        let mut raise = vec![0u8; grid.len()];
        let mut brim: Vec<usize> = Vec::new();
        for k in (0..grid.len()).filter(|&k| pool[k]) {
            // Those of the simulation stay: biomes & climate know them as water.
            if lagoon[near[k] as usize] {
                raise[k] = LAGOON;
            } else {
                raise[k] = FULL;
                brim.push(k);
            }
        }
        // The slopes around are raised too, less & less away from the hollow & not at all on the shore of the sea.
        let by_the_sea = |k: usize| AROUND.iter().any(|&way| { let to = grid.beside(k, way); wet[to] && !pool[to] });
        for step in 1..=BRIM {
            let share = if step == 1 { FULL } else { FULL / BRIM * (BRIM + 1 - step) };
            let mut next = Vec::new();
            for &k in &brim {
                for to in AROUND.map(|way| grid.beside(k, way)) {
                    if raise[to] == 0 && !wet[to] {
                        raise[to] = if by_the_sea(to) { share / 3 } else { share };
                        next.push(to);
                    }
                }
            }
            brim = next;
        }
        if raise.iter().all(|&f| f == 0) {
            raise.clear();
        }
        Self { grid, raise, lagoon }
    }

    /// Whether the water at `dir` is that of a lagoon.
    #[inline]
    pub fn lagoon_at(&self, dir: Vec3) -> bool {
        if self.raise.is_empty() {
            return false;
        }
        let (face, x, y) = self.grid.locate(dir);
        self.raise[self.grid.at(face, (x + 0.5) as usize, (y + 0.5) as usize)] == LAGOON
    }

    /// How much the ground must be raised above the sea at `dir`, in `[0, 1]`.
    #[inline]
    pub fn raise_at(&self, dir: Vec3) -> f32 {
        if self.raise.is_empty() {
            return 0.0;
        }
        let (face, x, y) = self.grid.locate(dir);
        let (i, j) = (x as usize, y as usize);
        let (i1, j1) = ((i + 1).min(self.grid.side - 1), (j + 1).min(self.grid.side - 1));
        let at = |x: usize, y: usize| match self.raise[self.grid.at(face, x, y)] {
            LAGOON => 0.0,
            share => f32::from(share) / f32::from(FULL),
        };
        let (tx, ty) = (x - i as f32, y - j as f32);
        let low = at(i, j) + (at(i1, j) - at(i, j)) * tx;
        let high = at(i, j1) + (at(i1, j1) - at(i, j1)) * tx;
        smoothstep(0.0, 0.7, low + (high - low) * ty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorldPipeline;

    #[test]
    fn the_grid_covers_the_planet_once() {
        let grid = Grid { side: 40 };
        let mut area = 0.0;
        for k in 0..grid.len() {
            let (face, y, x) = (k / 1600, k / 40 % 40, k % 40);
            let (f, u, v) = grid.locate(grid.dir(face, x as i32, y as i32));
            assert_eq!(grid.at(f, u.round() as usize, v.round() as usize), k);
            area += grid.area(k);
            for way in AROUND {
                let gap = (grid.dir(face, x as i32, y as i32) - {
                    let to = grid.beside(k, way);
                    grid.dir(to / 1600, (to % 40) as i32, (to / 40 % 40) as i32)
                }).length();
                assert!(gap < 0.09, "{gap} between neighbors");
            }
        }
        assert!((area - 1.0).abs() < 0.01, "{area}");
    }

    #[test]
    fn the_sea_does_not_stand_behind_the_coast() {
        for seed in ["terra-001", "gamma"] {
            let w = WorldPipeline::new().generate(WorldParams::from_preset("terrestre", seed));
            let (mesh, raw) = (&w.mesh, &w.raw_elevation.elevation_m);
            let left = find(mesh, raw, &Coast::new(mesh, raw, &w.params)).pool_of.iter().filter(|&&p| p != u32::MAX).count();
            assert!(left <= 3, "{seed}: {left} cells of gulfs without a strait");

            // Hollows of the noise are filled, but in the few lagoons that erosion closes.
            let coast = &w.rivers.coast;
            let found = find(mesh, &w.elevation.elevation_m, &Coast::new(mesh, &w.elevation.elevation_m, &w.params));
            let (grid, side) = (found.grid, found.grid.side);
            let hollows: Vec<usize> = (0..grid.len()).filter(|&k| found.pool[k] && !coast.pools.lagoon[found.near[k] as usize]).collect();
            let wet = hollows.iter().filter(|&&k| {
                let dir = grid.dir(k / (side * side), (k % side) as i32, (k / side % side) as i32);
                coast.ground_m(mesh, dir, found.near[k] as usize) <= 0.0
            }).count();
            assert!(hollows.len() > 50 && wet * 20 < hollows.len(), "{seed}: {wet} of {} points still under water", hollows.len());
            for i in (0..raw.len()).filter(|&i| coast.pools.lagoon[i]) {
                assert_eq!(w.surface.reef[i], 0.0, "{seed}: corals in a lagoon");
            }
        }
    }
}
