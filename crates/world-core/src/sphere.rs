use crate::math::Vec3;
use std::collections::HashMap;

/// Geodesic icosahedral spherical mesh stored in Structure-of-Arrays (SoA) layout.
/// Zero polar distortion, quasi-uniform cell areas, and compact CSR neighbor adjacency.
#[derive(Clone, Debug)]
pub struct SphereMesh {
    pub subdivision: u32,
    pub positions: Vec<Vec3>,
    pub lats: Vec<f32>,
    pub lons: Vec<f32>,
    /// Approximate spherical area fraction (in steradians, sums to ~4*PI).
    pub areas: Vec<f32>,
    /// Triangle indices (CCW winding outward) for WebGL2 / 3D rendering.
    pub triangles: Vec<[u32; 3]>,
    /// CSR offsets into `neighbors` (length = `cell_count() + 1`).
    pub neighbor_offsets: Vec<u32>,
    /// Flat neighbor vertex indices.
    pub neighbors: Vec<u32>,
    /// CSR offsets into `vertex_tris` (length = `cell_count() + 1`).
    pub vertex_tri_offsets: Vec<u32>,
    /// Flat incident triangle indices per vertex for exact C0 barycentric interpolation.
    pub vertex_tris: Vec<u32>,
    /// Average great-circle distance between neighboring cells (in radians).
    pub avg_edge_rad: f32,
}

impl SphereMesh {
    /// Generates a geodesic icosahedron subdivided `subdivision` times.
    /// Level 4 = 2,562 cells | Level 5 = 10,242 | Level 6 = 40,962 | Level 7 = 163,842.
    pub fn generate(subdivision: u32) -> Self {
        let subdivision = subdivision.clamp(2, 7);
        let phi = (1.0 + 5.0f32.sqrt()) * 0.5;

        let mut positions: Vec<Vec3> = vec![
            Vec3::new(-1.0, phi, 0.0),
            Vec3::new(1.0, phi, 0.0),
            Vec3::new(-1.0, -phi, 0.0),
            Vec3::new(1.0, -phi, 0.0),
            Vec3::new(0.0, -1.0, phi),
            Vec3::new(0.0, 1.0, phi),
            Vec3::new(0.0, -1.0, -phi),
            Vec3::new(0.0, 1.0, -phi),
            Vec3::new(phi, 0.0, -1.0),
            Vec3::new(phi, 0.0, 1.0),
            Vec3::new(-phi, 0.0, -1.0),
            Vec3::new(-phi, 0.0, 1.0),
        ]
        .into_iter()
        .map(Vec3::normalize)
        .collect();

        let mut triangles: Vec<[u32; 3]> = vec![
            [0, 11, 5],
            [0, 5, 1],
            [0, 1, 7],
            [0, 7, 10],
            [0, 10, 11],
            [1, 5, 9],
            [5, 11, 4],
            [11, 10, 2],
            [10, 7, 6],
            [7, 1, 8],
            [3, 9, 4],
            [3, 4, 2],
            [3, 2, 6],
            [3, 6, 8],
            [3, 8, 9],
            [4, 9, 5],
            [2, 4, 11],
            [6, 2, 10],
            [8, 6, 7],
            [9, 8, 1],
        ];

        for _ in 0..subdivision {
            let mut midpoint_cache: HashMap<(u32, u32), u32> =
                HashMap::with_capacity(triangles.len() * 2);
            let mut next_tris = Vec::with_capacity(triangles.len() * 4);

            let mut get_mid = |a: u32, b: u32, pos: &mut Vec<Vec3>| -> u32 {
                let key = if a < b { (a, b) } else { (b, a) };
                if let Some(&idx) = midpoint_cache.get(&key) {
                    return idx;
                }
                let mid = (pos[a as usize] + pos[b as usize]).normalize();
                let idx = pos.len() as u32;
                pos.push(mid);
                midpoint_cache.insert(key, idx);
                idx
            };

            for &[a, b, c] in &triangles {
                let ab = get_mid(a, b, &mut positions);
                let bc = get_mid(b, c, &mut positions);
                let ca = get_mid(c, a, &mut positions);

                next_tris.push([a, ab, ca]);
                next_tris.push([b, bc, ab]);
                next_tris.push([c, ca, bc]);
                next_tris.push([ab, bc, ca]);
            }
            triangles = next_tris;
        }

        // Ensure outward CCW winding for every triangle (important for backface culling in WebGL2).
        for tri in &mut triangles {
            let a = positions[tri[0] as usize];
            let b = positions[tri[1] as usize];
            let c = positions[tri[2] as usize];
            let normal = (b - a).cross(c - a);
            if normal.dot(a + b + c) < 0.0 {
                tri.swap(1, 2);
            }
        }

        let n = positions.len();
        let mut lats = Vec::with_capacity(n);
        let mut lons = Vec::with_capacity(n);
        for &p in &positions {
            let (lat, lon) = p.to_lat_lon();
            lats.push(lat);
            lons.push(lon);
        }

        // Build adjacency list, incident triangle list, & approximate dual-cell areas.
        let mut adj: Vec<Vec<u32>> = vec![Vec::with_capacity(6); n];
        let mut inc_tris: Vec<Vec<u32>> = vec![Vec::with_capacity(6); n];
        let mut areas = vec![0.0f32; n];
        for (ti, &[a, b, c]) in triangles.iter().enumerate() {
            let ti_u32 = ti as u32;
            inc_tris[a as usize].push(ti_u32);
            inc_tris[b as usize].push(ti_u32);
            inc_tris[c as usize].push(ti_u32);

            let pa = positions[a as usize];
            let pb = positions[b as usize];
            let pc = positions[c as usize];
            // Spherical triangle area approximation: 0.5 * |(b-a) x (c-a)|
            let tri_area = 0.5 * (pb - pa).cross(pc - pa).length();
            let third = tri_area / 3.0;
            areas[a as usize] += third;
            areas[b as usize] += third;
            areas[c as usize] += third;

            let pairs = [(a, b), (b, c), (c, a)];
            for (u, v) in pairs {
                let lu = &mut adj[u as usize];
                if !lu.contains(&v) {
                    lu.push(v);
                }
                let lv = &mut adj[v as usize];
                if !lv.contains(&u) {
                    lv.push(u);
                }
            }
        }

        // Pack into CSR format and compute average edge angle.
        let mut neighbor_offsets = Vec::with_capacity(n + 1);
        let mut neighbors = Vec::with_capacity(n * 6);
        let mut edge_sum = 0.0f64;
        let mut edge_count = 0u64;

        for (u, list) in adj.into_iter().enumerate() {
            neighbor_offsets.push(neighbors.len() as u32);
            let pu = positions[u];
            for v in list {
                let dot = pu.dot(positions[v as usize]).clamp(-1.0, 1.0);
                edge_sum += (dot as f64).acos();
                edge_count += 1;
                neighbors.push(v);
            }
        }
        neighbor_offsets.push(neighbors.len() as u32);

        let mut vertex_tri_offsets = Vec::with_capacity(n + 1);
        let mut vertex_tris = Vec::with_capacity(n * 6);
        for list in inc_tris {
            vertex_tri_offsets.push(vertex_tris.len() as u32);
            vertex_tris.extend(list);
        }
        vertex_tri_offsets.push(vertex_tris.len() as u32);

        let avg_edge_rad = if edge_count > 0 {
            (edge_sum / edge_count as f64) as f32
        } else {
            0.1
        };

        Self {
            subdivision,
            positions,
            lats,
            lons,
            areas,
            triangles,
            neighbor_offsets,
            neighbors,
            vertex_tri_offsets,
            vertex_tris,
            avg_edge_rad,
        }
    }

    #[inline]
    pub fn cell_count(&self) -> usize {
        self.positions.len()
    }

    #[inline]
    pub fn neighbors_of(&self, idx: usize) -> &[u32] {
        let start = self.neighbor_offsets[idx] as usize;
        let end = self.neighbor_offsets[idx + 1] as usize;
        &self.neighbors[start..end]
    }

    /// Fast greedy walk on the convex spherical mesh starting from `hint`.
    /// O(1) when called on spatially coherent pixels (e.g. flat map projections).
    /// The result does not depend on `hint`: the graphics card starts from other cells than the processor, and
    /// erosion turns the slightest difference between them into steps of 100 m.
    #[inline]
    pub fn nearest_cell_from(&self, dir: Vec3, hint: usize) -> usize {
        let mut cur = hint.min(self.positions.len().saturating_sub(1));
        let mut best_dot = self.positions[cur].dot(dir);

        loop {
            let mut next = cur;
            for &nb in self.neighbors_of(cur) {
                let d = self.positions[nb as usize].dot(dir);
                // Halfway between two cells, `f32` finds both as near: the lower index wins.
                if d > best_dot || (d == best_dot && (nb as usize) < next) {
                    best_dot = d;
                    next = nb as usize;
                }
            }
            if next == cur {
                return cur;
            }
            cur = next;
        }
    }

    /// Finds the nearest cell to `dir` starting from the best of the 12 icosahedral poles.
    #[inline]
    pub fn nearest_cell(&self, dir: Vec3) -> usize {
        let mut best = 0usize;
        let mut best_dot = self.positions[0].dot(dir);
        for i in 1..12.min(self.positions.len()) {
            let d = self.positions[i].dot(dir);
            if d > best_dot {
                best_dot = d;
                best = i;
            }
        }
        self.nearest_cell_from(dir, best)
    }

    /// Weights of the cells around `dir` whose nearest cell is `nearest`, adding up to 1. They
    /// vanish smoothly with distance, so that blended fields show neither the edges of cells nor
    /// those of the triangles between them. Unused entries have a zero weight.
    #[inline]
    pub fn smooth_weights(&self, dir: Vec3, nearest: usize) -> [(usize, f32); 7] {
        // Cells beyond the ring of neighbors are always further than this.
        let reach = 1.10 * self.avg_edge_rad;
        let inv = 1.0 / (reach * reach);
        let weight = |i: usize| {
            let near = (1.0 - (self.positions[i] - dir).length_sq() * inv).max(0.0);
            near * near
        };
        let mut out = [(nearest, 0.0f32); 7];
        out[0].1 = weight(nearest);
        let mut sum = out[0].1;
        for (slot, &nb) in out[1..].iter_mut().zip(self.neighbors_of(nearest)) {
            *slot = (nb as usize, weight(nb as usize));
            sum += slot.1;
        }
        let inv = 1.0 / sum.max(1e-9);
        out.map(|(i, w)| (i, w * inv))
    }

    /// Returns the nearest cell and exact C0-continuous spherical barycentric weights
    /// on the enclosing icosahedral triangle `(a, b, c)` — zero Voronoi seams!
    #[inline]
    pub fn sample_weights_from(&self, dir: Vec3, hint: usize) -> (usize, [(usize, f32); 3]) {
        let c0 = self.nearest_cell_from(dir, hint);

        let start = self.vertex_tri_offsets[c0] as usize;
        let end = self.vertex_tri_offsets[c0 + 1] as usize;

        let mut best_tri = self.vertex_tris[start] as usize;
        let mut best_min_w = f32::NEG_INFINITY;
        let mut best_w = [1.0f32, 0.0, 0.0];

        for &ti in &self.vertex_tris[start..end] {
            let [ia, ib, ic] = self.triangles[ti as usize];
            let a = self.positions[ia as usize];
            let b = self.positions[ib as usize];
            let c = self.positions[ic as usize];

            // Signed spherical triangle sub-volumes (all >= 0 iff `dir` is inside CCW triangle (a,b,c))
            let wa = dir.dot(b.cross(c));
            let wb = dir.dot(c.cross(a));
            let wc = dir.dot(a.cross(b));

            let min_w = wa.min(wb).min(wc);
            if min_w >= -1e-7 {
                let wa = wa.max(0.0);
                let wb = wb.max(0.0);
                let wc = wc.max(0.0);
                let inv = 1.0 / (wa + wb + wc).max(1e-12);
                return (
                    c0,
                    [
                        (ia as usize, wa * inv),
                        (ib as usize, wb * inv),
                        (ic as usize, wc * inv),
                    ],
                );
            }
            if min_w > best_min_w {
                best_min_w = min_w;
                best_tri = ti as usize;
                best_w = [wa, wb, wc];
            }
        }

        // Fallback (numerical boundary): clamp best incident triangle's weights.
        let [ia, ib, ic] = self.triangles[best_tri];
        let wa = best_w[0].max(0.0);
        let wb = best_w[1].max(0.0);
        let wc = best_w[2].max(0.0);
        let inv = 1.0 / (wa + wb + wc).max(1e-12);
        (
            c0,
            [
                (ia as usize, wa * inv),
                (ib as usize, wb * inv),
                (ic as usize, wc * inv),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geodesic_euler_characteristic_and_nearest_walk() {
        let mesh = SphereMesh::generate(4);
        let v = mesh.cell_count();
        let f = mesh.triangles.len();
        let e = mesh.neighbors.len() / 2;
        assert_eq!(v, 10 * 4usize.pow(4) + 2);
        assert_eq!(f, 20 * 4usize.pow(4));
        assert_eq!(v as i64 - e as i64 + f as i64, 2);

        // Verify greedy walk matches brute force for sample directions.
        let dirs = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-0.4, 0.7, -0.5).normalize(),
            Vec3::new(0.2, -0.9, 0.3).normalize(),
        ];
        for dir in dirs {
            let fast = mesh.nearest_cell(dir);
            let brute = mesh
                .positions
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.dot(dir).partial_cmp(&b.1.dot(dir)).unwrap())
                .unwrap()
                .0;
            assert_eq!(fast, brute);
        }
    }

    #[test]
    fn the_nearest_cell_does_not_depend_on_where_the_walk_starts() {
        let mesh = SphereMesh::generate(5);
        let mut ties = 0;
        for a in 0..mesh.cell_count() {
            for &b in mesh.neighbors_of(a) {
                let (from, to) = (mesh.positions[a], mesh.positions[b as usize]);
                let dir = (from + to).normalize();
                ties += usize::from(from.dot(dir) == to.dot(dir));
                assert_eq!(mesh.nearest_cell_from(dir, a), mesh.nearest_cell_from(dir, b as usize), "between {a} and {b}");
            }
        }
        assert!(ties > 1000, "{ties} ties");
    }
}
