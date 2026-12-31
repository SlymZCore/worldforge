//! Sea water that the drawn coast cuts off from the ocean.
//!
//! The simulation only knows land & sea cells; the coast of the maps winds between them (see `mouths`). A strait one
//! cell wide can end up closed there, and hollows of the noise can lie below the sea behind the shore: salt water &
//! corals would stand in the middle of the land. This finds such waters, on a grid finer than the cells.

use crate::mouths::Coast;
use crate::refine::BROAD_RAD;
use rayon::prelude::*;
use world_core::math::{smoothstep, Vec3};
use world_core::{SphereMesh, WorldParams};

/// Points of the grid across a cell, at the middle of the faces of the cube (they are denser elsewhere), and across
/// one of the finest mesh, whose coast strays less from its cells.
const FINENESS: (f32, f32) = (5.0, 3.0);
/// Points on a side of the blocks that the grid is cut in. Only those near a coast are looked at one by one.
const BLOCK: usize = 16;
const AREA: usize = BLOCK * BLOCK;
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
        let fineness = if mesh.avg_edge_rad < BROAD_RAD { FINENESS.1 } else { FINENESS.0 };
        Self { side: ((2.0 * fineness / mesh.avg_edge_rad).ceil() as usize).next_multiple_of(BLOCK) }
    }

    /// Blocks along a face, and in all
    fn row(self) -> usize {
        self.side / BLOCK
    }
    fn blocks(self) -> usize {
        6 * self.row() * self.row()
    }
    /// Direction of the point `at` of a block, in rows
    fn dir_in(self, block: usize, at: usize) -> Vec3 {
        let (face, x, y) = self.place(block, at);
        self.dir(face, x as i32, y as i32)
    }
    /// Face & position on it of the point `at` of a block
    fn place(self, block: usize, at: usize) -> (usize, usize, usize) {
        let row = self.row();
        (block / (row * row), block % row * BLOCK + at % BLOCK, block / row % row * BLOCK + at / BLOCK)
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

    /// Block of a point & where it is there
    #[inline]
    fn at(self, face: usize, x: usize, y: usize) -> (usize, usize) {
        ((face * self.row() + y / BLOCK) * self.row() + x / BLOCK, y % BLOCK * BLOCK + x % BLOCK)
    }

    /// The point `(dx, dy)` further, maybe on another face.
    fn beside(self, (block, at): (usize, usize), (dx, dy): (i32, i32)) -> (usize, usize) {
        let (x, y) = ((at % BLOCK) as i32 + dx, (at / BLOCK) as i32 + dy);
        let inside = 0..BLOCK as i32;
        if inside.contains(&x) && inside.contains(&y) {
            return (block, y as usize * BLOCK + x as usize);
        }
        let (face, x, y) = self.place(block, at);
        let (x, y) = (x as i32 + dx, y as i32 + dy);
        let inside = 0..self.side as i32;
        if inside.contains(&x) && inside.contains(&y) {
            return self.at(face, x as usize, y as usize);
        }
        let (face, x, y) = self.locate(self.dir(face, x, y));
        self.at(face, x.round() as usize, y.round() as usize)
    }

    /// Share of the planet around a point.
    fn area(self, (block, at): (usize, usize)) -> f32 {
        let (_, x, y) = self.place(block, at);
        let at = |v: usize| (2 * v + 1) as f32 / self.side as f32 - 1.0;
        let (u, v) = (at(x), at(y));
        (1.0 + u * u + v * v).powf(-1.5) / (std::f32::consts::PI * (self.side * self.side) as f32)
    }
}

const AROUND: [(i32, i32); 8] = [(1, 0), (0, 1), (1, 1), (-1, 1), (-1, 0), (0, -1), (-1, -1), (1, -1)];

/// Block without any coast
const PLAIN: u32 = u32::MAX;

/// Waters cut off from the ocean, in the blocks near a coast.
struct Found {
    grid: Grid,
    /// Number of each block among those, or `PLAIN`
    number: Vec<u32>,
    listed: Vec<u32>,
    /// Whether each point of these blocks lies in such waters, and in any.
    pool: Vec<bool>,
    wet: Vec<bool>,
    /// Cell of each point.
    near: Vec<u32>,
    /// Pool in which each sea cell lies, if it has no other water: one of its points, or `u32::MAX`.
    pool_of: Vec<u32>,
}

impl Found {
    /// Place in the lists of a point, if its block is there.
    fn index(&self, (block, at): (usize, usize)) -> Option<usize> {
        let n = self.number[block];
        (n != PLAIN).then(|| n as usize * AREA + at)
    }

    fn point(&self, k: usize) -> (usize, usize) {
        (self.listed[k / AREA] as usize, k % AREA)
    }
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
    // Blocks that a cell of a coast may reach, with the brim that is raised around hollows
    let margin = (1.3 * mesh.avg_edge_rad * 0.5 * side as f32 * 1.7) as i32 + i32::from(BRIM) + 1;
    let margin = margin.min(BLOCK as i32); // further apart, the points below would step over a block
    let mut coastal = vec![false; grid.blocks()];
    for i in (0..h.len()).filter(|&i| mixed[i]) {
        let (face, x, y) = grid.locate(mesh.positions[i]);
        for (dx, dy) in [(-margin, -margin), (0, -margin), (margin, -margin), (-margin, 0), (0, 0), (margin, 0), (-margin, margin), (0, margin), (margin, margin)] {
            let (face, x, y) = grid.locate(grid.dir(face, x as i32 + dx, y as i32 + dy));
            coastal[grid.at(face, x.round() as usize, y.round() as usize).0] = true;
        }
    }
    loop {
        let found = look(mesh, h, coast, grid, &mixed, &coastal);
        match found {
            Ok(found) => return found,
            // Whole blocks of a sea that is not the ocean
            Err(closed) => closed.into_iter().for_each(|b| coastal[b] = true),
        }
    }
}

/// `find`, or blocks that must be looked at point by point too.
fn look(mesh: &SphereMesh, h: &[f32], coast: &Coast, grid: Grid, mixed: &[bool], coastal: &[bool]) -> Result<Found, Vec<usize>> {
    let listed: Vec<u32> = (0..grid.blocks() as u32).filter(|&b| coastal[b as usize]).collect();
    let mut number = vec![PLAIN; grid.blocks()];
    listed.iter().enumerate().for_each(|(n, &b)| number[b as usize] = n as u32);
    let (wet, near): (Vec<bool>, Vec<u32>) = listed
        .par_iter()
        .flat_map_iter(|&block| {
            let mut near = mesh.nearest_cell(grid.dir_in(block as usize, 0));
            (0..AREA).map(move |at| {
                let dir = grid.dir_in(block as usize, at);
                near = mesh.nearest_cell_from(dir, near);
                (if mixed[near] { coast.ground_m(mesh, dir, near) <= 0.0 } else { h[near] <= 0.0 }, near as u32)
            })
        })
        .unzip();
    // The others hold only land or only water.
    let sea: Vec<bool> = (0..grid.blocks()).into_par_iter().map(|b| !coastal[b] && h[mesh.nearest_cell(grid.dir_in(b, AREA / 2 + BLOCK / 2))] <= 0.0).collect();

    // Joins each point of water to those next to it; the smallest index stands for the whole. Then come the blocks of
    // open sea, each as one point.
    let points = wet.len();
    let mut parent: Vec<u32> = (0..(points + grid.blocks()) as u32).collect();
    let water = |(block, at): (usize, usize)| match number[block] {
        PLAIN => sea[block].then_some(points + block),
        n => Some(n as usize * AREA + at).filter(|&k| wet[k]),
    };
    let mut join = |a: usize, b: usize| {
        let (a, b) = (root(&mut parent, a as u32), root(&mut parent, b as u32));
        parent[a.max(b) as usize] = a.min(b);
    };
    let rim = |at: usize| [at % BLOCK, at / BLOCK].iter().any(|v| [0, BLOCK - 1].contains(v));
    for k in (0..points).filter(|&k| wet[k]) {
        let here = (listed[k / AREA] as usize, k % AREA);
        // Half of the ways are enough, but on the edges of a block.
        for &way in &AROUND[..if rim(here.1) { 8 } else { 4 }] {
            if let Some(to) = water(grid.beside(here, way)) {
                join(k, to);
            }
        }
    }
    for block in (0..grid.blocks()).filter(|&b| sea[b]) {
        for at in (0..AREA).filter(|&at| rim(at)) {
            for way in &AROUND[..] {
                if let Some(to) = water(grid.beside((block, at), *way)).filter(|&to| to != points + block) {
                    join(points + block, to);
                }
            }
        }
    }
    let mut area = vec![0.0f32; parent.len()];
    let roots: Vec<u32> = (0..parent.len()).map(|k| if if k < points { wet[k] } else { sea[k - points] } { root(&mut parent, k as u32) } else { u32::MAX }).collect();
    for (k, &r) in roots.iter().enumerate().filter(|(_, &r)| r != u32::MAX) {
        area[r as usize] += if k < points { grid.area((listed[k / AREA] as usize, k % AREA)) } else { AREA as f32 * grid.area((k - points, AREA / 2 + BLOCK / 2)) };
    }
    let closed = |k: usize| roots[k] != u32::MAX && area[roots[k] as usize] < OWN_SEA;
    let unseen: Vec<usize> = (0..grid.blocks()).filter(|&b| closed(points + b)).collect();
    if !unseen.is_empty() {
        return Err(unseen);
    }
    let pool: Vec<bool> = (0..points).map(closed).collect();

    let mut pool_of = vec![u32::MAX; h.len()];
    let mut open = vec![false; h.len()];
    for k in (0..points).filter(|&k| wet[k] && h[near[k] as usize] <= 0.0) {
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
    Ok(Found { grid, number, listed, pool, wet, near, pool_of })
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
    /// Number of each block where something must be raised, or `PLAIN`; empty if there is none.
    number: Vec<u32>,
    /// How much the ground must be raised above the sea there, up to `FULL`, or `LAGOON` in waters that stay.
    raise: Vec<u8>,
    /// Sea cells whose water does not reach the ocean: lagoons, without corals.
    pub lagoon: Vec<bool>,
}

impl Pools {
    pub fn none(mesh: &SphereMesh) -> Self {
        Self { grid: Grid::of(mesh), number: Vec::new(), raise: Vec::new(), lagoon: vec![false; mesh.cell_count()] }
    }

    pub fn of(mesh: &SphereMesh, h: &[f32], coast: &Coast) -> Self {
        let found = find(mesh, h, coast);
        let (grid, points) = (found.grid, found.wet.len());
        let lagoon: Vec<bool> = found.pool_of.iter().map(|&p| p != u32::MAX).collect();
        let mut raise = vec![0u8; points];
        let mut brim: Vec<usize> = Vec::new();
        for k in (0..points).filter(|&k| found.pool[k]) {
            // Those of the simulation stay: biomes & climate know them as water.
            if lagoon[found.near[k] as usize] {
                raise[k] = LAGOON;
            } else {
                raise[k] = FULL;
                brim.push(k);
            }
        }
        // The slopes around are raised too, less & less away from the hollow & not at all on the shore of the sea.
        let beside = |k: usize| AROUND.map(|way| found.index(grid.beside(found.point(k), way))).into_iter().flatten();
        let by_the_sea = |k: usize| beside(k).any(|to| found.wet[to] && !found.pool[to]);
        for step in 1..=BRIM {
            let share = if step == 1 { FULL } else { FULL / BRIM * (BRIM + 1 - step) };
            let mut next = Vec::new();
            for &k in &brim {
                for to in beside(k) {
                    if raise[to] == 0 && !found.wet[to] {
                        raise[to] = if by_the_sea(to) { share / 3 } else { share };
                        next.push(to);
                    }
                }
            }
            brim = next;
        }
        // Few blocks have any.
        let (mut number, mut kept) = (Vec::new(), Vec::new());
        for (n, block) in raise.chunks_exact(AREA).enumerate().filter(|(_, block)| block.iter().any(|&f| f != 0)) {
            if number.is_empty() {
                number = vec![PLAIN; grid.blocks()];
            }
            number[found.listed[n] as usize] = (kept.len() / AREA) as u32;
            kept.extend_from_slice(block);
        }
        Self { grid, number, raise: kept, lagoon }
    }

    #[inline]
    fn share(&self, face: usize, x: usize, y: usize) -> u8 {
        let (block, at) = self.grid.at(face, x, y);
        match self.number[block] {
            PLAIN => 0,
            n => self.raise[n as usize * AREA + at],
        }
    }

    /// Whether the water at `dir` is that of a lagoon.
    #[inline]
    pub fn lagoon_at(&self, dir: Vec3) -> bool {
        if self.number.is_empty() {
            return false;
        }
        let (face, x, y) = self.grid.locate(dir);
        self.share(face, (x + 0.5) as usize, (y + 0.5) as usize) == LAGOON
    }

    /// How much the ground must be raised above the sea at `dir`, in `[0, 1]`.
    #[inline]
    pub fn raise_at(&self, dir: Vec3) -> f32 {
        if self.number.is_empty() {
            return 0.0;
        }
        let (face, x, y) = self.grid.locate(dir);
        let (i, j) = (x as usize, y as usize);
        let (i1, j1) = ((i + 1).min(self.grid.side - 1), (j + 1).min(self.grid.side - 1));
        let at = |x: usize, y: usize| match self.share(face, x, y) {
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
        let grid = Grid { side: 48 };
        let mut area = 0.0;
        for k in 0..6 * 48 * 48 {
            let point = (k / AREA, k % AREA);
            let (f, u, v) = grid.locate(grid.dir_in(point.0, point.1));
            assert_eq!(grid.at(f, u.round() as usize, v.round() as usize), point);
            area += grid.area(point);
            for way in AROUND {
                let to = grid.beside(point, way);
                let gap = (grid.dir_in(point.0, point.1) - grid.dir_in(to.0, to.1)).length();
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
            let hollows: Vec<usize> = (0..found.pool.len()).filter(|&k| found.pool[k] && !coast.pools.lagoon[found.near[k] as usize]).collect();
            let wet = hollows.iter().filter(|&&k| {
                let (block, at) = found.point(k);
                let dir = found.grid.dir_in(block, at);
                coast.ground_m(mesh, dir, found.near[k] as usize) <= 0.0
            }).count();
            assert!(hollows.len() > 50 && wet * 20 < hollows.len(), "{seed}: {wet} of {} points still under water", hollows.len());
            for i in (0..raw.len()).filter(|&i| coast.pools.lagoon[i]) {
                assert_eq!(w.surface.reef[i], 0.0, "{seed}: corals in a lagoon");
            }
        }
    }
}
