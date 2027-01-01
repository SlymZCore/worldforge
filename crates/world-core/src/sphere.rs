use crate::math::Vec3;
use std::sync::Mutex;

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

/// Triangles of the icosahedron that all levels start from.
const FACES: [[u32; 3]; 20] = [
    [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11],
    [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
    [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
    [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
];
/// In how many pieces the finest level cuts the edges of the one before.
pub const FINE_CUTS: u32 = 6;
/// Cells that a thread takes care of at once.
pub const RUN: usize = 4096;

/// Does `work` on every item, from all cores.
pub fn share_out<I: Iterator<Item: Send> + Send>(items: I, work: impl Fn(I::Item) + Sync) {
    let items = Mutex::new(items);
    let next = || items.lock().unwrap().next();
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| while let Some(item) = next() { work(item) });
        }
    });
}

fn lats_lons(positions: &[Vec3]) -> (Vec<f32>, Vec<f32>) {
    let (mut lats, mut lons) = (vec![0.0f32; positions.len()], vec![0.0f32; positions.len()]);
    share_out(positions.chunks(RUN).zip(lats.chunks_mut(RUN).zip(lons.chunks_mut(RUN))), |(positions, (lats, lons))| {
        positions.iter().zip(lats.iter_mut().zip(lons)).for_each(|(p, (lat, lon))| (*lat, *lon) = p.to_lat_lon());
    });
    (lats, lons)
}

/// Place of `v` in a list whose end is filled with `u32::MAX`, or the first free one.
fn slot<const K: usize>(list: &[u32; K], v: u32) -> usize {
    list.iter().position(|&own| own == v || own == u32::MAX).unwrap()
}

impl SphereMesh {
    /// Generates a geodesic icosahedron subdivided `subdivision` times.
    /// Level 4 = 2,562 cells | Level 5 = 10,242 | Level 6 = 40,962 | Level 7 = 163,842 (~60 km on Earth).
    /// Level 8 cuts the edges of level 7 in [`FINE_CUTS`] instead of 2: 5,898,242 cells (~10 km).
    pub fn generate(subdivision: u32) -> Self {
        if subdivision > 7 {
            return Self::generate(7).cut(FINE_CUTS);
        }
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

        let mut triangles: Vec<[u32; 3]> = FACES.to_vec();

        for _ in 0..subdivision {
            // Middles of the edges, at their lower end beside the other one: a cell has six neighbors at most.
            let mut middles = vec![([u32::MAX; 6], [0u32; 6]); positions.len()];
            let mut next_tris = Vec::with_capacity(triangles.len() * 4);

            let mut get_mid = |a: u32, b: u32, pos: &mut Vec<Vec3>| -> u32 {
                let (ends, middles) = &mut middles[a.min(b) as usize];
                let at = slot(ends, a.max(b));
                if ends[at] == u32::MAX {
                    (ends[at], middles[at]) = (a.max(b), pos.len() as u32);
                    pos.push((pos[a as usize] + pos[b as usize]).normalize());
                }
                middles[at]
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
        let (lats, lons) = lats_lons(&positions);

        // Build adjacency list, incident triangle list, & approximate dual-cell areas.
        let mut adj = vec![[u32::MAX; 6]; n];
        let mut inc_tris = adj.clone();
        let mut areas = vec![0.0f32; n];
        for (ti, &[a, b, c]) in triangles.iter().enumerate() {
            let ti_u32 = ti as u32;
            for i in [a, b, c] {
                let list = &mut inc_tris[i as usize];
                list[slot(list, ti_u32)] = ti_u32;
            }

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
                lu[slot(lu, v)] = v;
                let lv = &mut adj[v as usize];
                lv[slot(lv, u)] = u;
            }
        }

        // Pack into CSR format and compute average edge angle.
        let mut angles = vec![[0.0f64; 6]; n];
        share_out(angles.chunks_mut(RUN).zip(adj.chunks(RUN)).zip(positions.chunks(RUN)), |((angles, adj), own)| {
            for ((angles, list), pu) in angles.iter_mut().zip(adj).zip(own) {
                for (angle, &v) in angles.iter_mut().zip(list).filter(|(_, &v)| v != u32::MAX) {
                    *angle = (pu.dot(positions[v as usize]).clamp(-1.0, 1.0) as f64).acos();
                }
            }
        });
        let pack = |lists: &[[u32; 6]]| {
            let (mut offsets, mut all) = (Vec::with_capacity(n + 1), Vec::with_capacity(n * 6));
            offsets.push(0);
            for list in lists {
                all.extend(list.iter().filter(|&&v| v != u32::MAX));
                offsets.push(all.len() as u32);
            }
            (offsets, all)
        };
        let (neighbor_offsets, neighbors) = pack(&adj);
        let (vertex_tri_offsets, vertex_tris) = pack(&inc_tris);
        // The angle of a missing neighbor is 0.
        let edge_sum = angles.iter().flatten().fold(0.0f64, |sum, a| sum + a);
        let avg_edge_rad = (edge_sum / neighbors.len() as f64) as f32;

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

    /// The mesh whose edges are cut in `k`. Its first cells are those of this one, in the same order; then come those
    /// along each edge, then those inside each triangle.
    pub fn cut(&self, k: u32) -> Self {
        let k = k as usize;
        let (old, faces) = (self.cell_count(), self.triangles.len());
        let edges = faces * 3 / 2;
        let inner = (k - 1) * (k - 2) / 2;
        let n = old + edges * (k - 1) + faces * inner;

        // Number of each edge, kept at its lower end beside the other one
        let mut number = vec![u32::MAX; self.neighbors.len()];
        let mut ends = Vec::with_capacity(edges);
        for a in 0..old {
            for at in self.neighbor_offsets[a] as usize..self.neighbor_offsets[a + 1] as usize {
                if self.neighbors[at] as usize > a {
                    number[at] = ends.len() as u32;
                    ends.push((a, self.neighbors[at] as usize));
                }
            }
        }
        // Cell at `step` / k of the way from `a` to `b`
        let along = |a: u32, b: u32, step: usize| -> u32 {
            if step == 0 { return a }
            if step == k { return b }
            let (lo, hi, step) = if a < b { (a, b, step) } else { (b, a, k - step) };
            let from = self.neighbor_offsets[lo as usize] as usize;
            let at = from + self.neighbors_of(lo as usize).iter().position(|&nb| nb == hi).unwrap();
            (old + number[at] as usize * (k - 1) + step - 1) as u32
        };

        let share = 1.0 / k as f32;
        let mut positions = vec![Vec3::ZERO; n];
        let (corners, others) = positions.split_at_mut(old);
        corners.copy_from_slice(&self.positions);
        let (sides, middles) = others.split_at_mut(edges * (k - 1));
        share_out(sides.chunks_mut(RUN * (k - 1)).zip(ends.chunks(RUN)), |(cells, ends)| {
            for (cells, &(a, b)) in cells.chunks_exact_mut(k - 1).zip(ends) {
                let (a, b) = (self.positions[a], self.positions[b]);
                for (cell, s) in cells.iter_mut().zip(1..) {
                    *cell = (a * ((k - s) as f32 * share) + b * (s as f32 * share)).normalize();
                }
            }
        });
        // Each triangle is cut in rows; `(i, j)` counts the steps from its first corner towards the two others.
        let places: Vec<(usize, usize)> = (1..k - 1).flat_map(|i| (1..k - i).map(move |j| (i, j))).collect();
        share_out(middles.chunks_mut(RUN * inner.max(1)).zip(self.triangles.chunks(RUN)), |(cells, tris)| {
            for (cells, tri) in cells.chunks_exact_mut(inner.max(1)).zip(tris) {
                let [a, b, c] = tri.map(|i| self.positions[i as usize]);
                for (cell, &(i, j)) in cells.iter_mut().zip(&places) {
                    *cell = (a * ((k - i - j) as f32 * share) + b * (i as f32 * share) + c * (j as f32 * share)).normalize();
                }
            }
        });

        let at = |i: usize, j: usize| i * (k + 1) + j;
        let mut pieces = Vec::with_capacity(k * k);
        for i in 0..k {
            for j in 0..k - i {
                pieces.push([at(i, j), at(i + 1, j), at(i, j + 1)]);
                if i + j + 1 < k {
                    pieces.push([at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]);
                }
            }
        }
        let (mut triangles, mut lengths) = (vec![[0u32; 3]; faces * k * k], vec![0.0f64; faces]);
        share_out(triangles.chunks_mut(RUN * k * k).zip(lengths.chunks_mut(RUN)).enumerate(), |(run, (triangles, lengths))| {
            let mut grid = vec![0u32; (k + 1) * (k + 1)];
            for (own, (triangles, length)) in triangles.chunks_exact_mut(k * k).zip(lengths).enumerate() {
                let f = run * RUN + own;
                let [a, b, c] = self.triangles[f];
                for (&(i, j), cell) in places.iter().zip(old + edges * (k - 1) + f * inner..) {
                    grid[at(i, j)] = cell as u32;
                }
                for s in 0..=k {
                    grid[at(s, 0)] = along(a, b, s);
                    grid[at(0, s)] = along(a, c, s);
                    grid[at(k - s, s)] = along(b, c, s);
                }
                for (tri, piece) in triangles.iter_mut().zip(&pieces) {
                    *tri = piece.map(|p| grid[p]);
                    *length += f64::from((positions[tri[1] as usize] - positions[tri[0] as usize]).length());
                }
            }
        });

        // Triangles around each place of `grid` in order, each with the corner that lies there
        let mut around = vec![Vec::new(); (k + 1) * (k + 1)];
        for (t, piece) in pieces.iter().enumerate() {
            (0..3).for_each(|s| around[piece[s]].push((t, s)));
        }
        // Calls `f` for those around a cell, in order too.
        let visit = |cell: usize, f: &mut dyn FnMut(usize, usize)| {
            let mut in_face = |face: usize, place: usize| around[place].iter().for_each(|&(t, s)| f(face * k * k + t, s));
            let incident = |a: usize| &self.vertex_tris[self.vertex_tri_offsets[a] as usize..self.vertex_tri_offsets[a + 1] as usize];
            let corner = |face: u32, a: usize| self.triangles[face as usize].iter().position(|&c| c as usize == a);
            let place = [(0, 0), (k, 0), (0, k)];
            if let Some(middle) = cell.checked_sub(old + edges * (k - 1)) {
                let (i, j) = places[middle % inner];
                in_face(middle / inner, at(i, j));
            } else if let Some(side) = cell.checked_sub(old) {
                let ((a, b), s) = (ends[side / (k - 1)], side % (k - 1) + 1);
                for &face in incident(a) {
                    if let Some(to) = corner(face, b) {
                        let (from, to) = (place[corner(face, a).unwrap()], place[to]);
                        in_face(face as usize, at((from.0 * (k - s) + to.0 * s) / k, (from.1 * (k - s) + to.1 * s) / k));
                    }
                }
            } else {
                for &face in incident(cell) {
                    let (i, j) = place[corner(face, cell).unwrap()];
                    in_face(face as usize, at(i, j));
                }
            }
        };
        // All cells have six neighbors, but the 12 corners of the icosahedron.
        let start = |i: usize| if i < 12 { 5 * i } else { 6 * i - 12 };
        let offsets: Vec<u32> = (0..=n).map(|i| start(i) as u32).collect();
        let (mut neighbors, mut vertex_tris, mut areas) = (vec![0u32; start(n)], vec![0u32; start(n)], vec![0.0f32; n]);
        let fill = |(cell, ((neighbors, tris), area)): (usize, ((&mut [u32], &mut [u32]), &mut f32))| {
            let mut slots = neighbors.iter_mut().zip(tris);
            visit(cell, &mut |t, s| {
                let tri = triangles[t];
                let [a, b, c] = tri.map(|i| positions[i as usize]);
                // Around a cell, each triangle has one neighbor that the previous one does not.
                let (nb, own) = slots.next().unwrap();
                (*nb, *own) = (tri[(s + 1) % 3], t as u32);
                *area += 0.5 * (b - a).cross(c - a).length() / 3.0;
            });
        };
        let ((nbs, nbs_6), (tris, tris_6), (own, own_6)) = (neighbors.split_at_mut(60), vertex_tris.split_at_mut(60), areas.split_at_mut(12));
        (0..).zip(nbs.chunks_mut(5).zip(tris.chunks_mut(5)).zip(own)).for_each(fill);
        share_out((12..).step_by(RUN).zip(nbs_6.chunks_mut(6 * RUN).zip(tris_6.chunks_mut(6 * RUN)).zip(own_6.chunks_mut(RUN))), |(first, ((nbs, tris), own))| {
            (first..).zip(nbs.chunks_mut(6).zip(tris.chunks_mut(6)).zip(own)).for_each(fill);
        });
        let (lats, lons) = lats_lons(&positions);
        Self {
            subdivision: self.subdivision + 1,
            avg_edge_rad: (lengths.iter().sum::<f64>() / triangles.len() as f64) as f32,
            positions,
            lats,
            lons,
            areas,
            triangles,
            neighbor_offsets: offsets.clone(),
            neighbors,
            vertex_tri_offsets: offsets,
            vertex_tris,
        }
    }

    #[inline]
    pub fn cell_count(&self) -> usize {
        self.positions.len()
    }

    #[inline]
    pub fn neighbors_of(&self, idx: usize) -> &[u32] {
        // Part of a mesh, as erosion makes: its cells have as many neighbors as were kept.
        if self.vertex_tris.is_empty() {
            return &self.neighbors[self.neighbor_offsets[idx] as usize..self.neighbor_offsets[idx + 1] as usize];
        }
        // As in `neighbor_offsets`, without a wait for memory: only the 12 corners of the icosahedron have five.
        if idx < 12 { &self.neighbors[5 * idx..][..5] } else { &self.neighbors[6 * idx - 12..][..6] }
    }

    /// Fast greedy walk on the convex spherical mesh starting from `hint`.
    /// O(1) when called on spatially coherent pixels (e.g. flat map projections).
    /// The result does not depend on `hint`: the graphics card starts from other cells than the processor, and
    /// erosion turns the slightest difference between them into steps of 100 m.
    #[inline]
    pub fn nearest_cell_from(&self, dir: Vec3, hint: usize) -> usize {
        // Not from their dot product with `dir`: so close to 1, it would misplace the limits of cells by 500 m.
        let far = |i: usize| (self.positions[i] - dir).length_sq();
        let mut cur = hint.min(self.positions.len().saturating_sub(1));
        let mut best = far(cur);

        loop {
            let mut next = cur;
            for &nb in self.neighbors_of(cur) {
                let d = far(nb as usize);
                // Halfway between two cells, `f32` finds both as near: the lower index wins.
                if d < best || (d == best && (nb as usize) < next) {
                    best = d;
                    next = nb as usize;
                }
            }
            if next == cur {
                return cur;
            }
            cur = next;
        }
    }

    /// Finds the nearest cell to `dir`, from the triangles that lead to it: each one was cut in four, in order.
    #[inline]
    pub fn nearest_cell(&self, dir: Vec3) -> usize {
        let corners = |f: usize| FACES[f].map(|i| self.positions[i as usize]);
        let (mut at, mut best) = (0usize, f32::MIN);
        for f in 0..FACES.len() {
            let [a, b, c] = corners(f);
            let d = (a + b + c).dot(dir);
            if d > best {
                (at, best) = (f, d);
            }
        }
        let [mut a, mut b, mut c] = corners(at);
        for _ in 0..self.subdivision.min(7) {
            let [ab, bc, ca] = [(a + b).normalize(), (b + c).normalize(), (c + a).normalize()];
            // Whether `dir` lies on the same side as `corner` of the line that cuts it off
            let beyond = |corner: Vec3, p: Vec3, q: Vec3| { let n = p.cross(q); n.dot(dir) * n.dot(corner) > 0.0 };
            let child;
            (child, [a, b, c]) = if beyond(a, ab, ca) {
                (0, [a, ab, ca])
            } else if beyond(b, bc, ab) {
                (1, [b, bc, ab])
            } else if beyond(c, ca, bc) {
                (2, [c, ca, bc])
            } else {
                (3, [ab, bc, ca])
            };
            at = 4 * at + child;
        }
        // Pieces of one triangle follow each other.
        self.nearest_cell_from(dir, self.triangles[at * (self.triangles.len() / (FACES.len() << (2 * self.subdivision.min(7))))][0] as usize)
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
            // From the differences between points: products of whole positions would lose 5 % of a cell of 10 km.
            let (ab, ac, ap) = (self.positions[ib as usize] - a, self.positions[ic as usize] - a, dir - a);
            let n = ab.cross(ac);
            let inv = 1.0 / n.length_sq().max(1e-30);
            // Shares of the triangle, all >= 0 if `dir` lies in it
            let (wb, wc) = (ap.cross(ac).dot(n) * inv, ab.cross(ap).dot(n) * inv);
            let wa = 1.0 - wb - wc;

            let min_w = wa.min(wb).min(wc);
            if min_w >= -1e-4 {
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

    #[test]
    fn weights_find_a_point_again() {
        let mesh = SphereMesh::generate(5).cut(FINE_CUTS);
        for k in 0..3000 {
            let dir = Vec3::from_lat_lon((k as f32 * 0.37).sin() * 1.5, k as f32 * 0.61);
            let (near, weights) = mesh.sample_weights_from(dir, mesh.nearest_cell(dir));
            let found = weights.iter().fold(Vec3::ZERO, |sum, &(i, w)| sum + mesh.positions[i] * w).normalize();
            assert!((found - dir).length() < 2e-3 * mesh.avg_edge_rad && weights.iter().any(|w| w.0 == near), "{dir:?}: {found:?}");
        }
    }

    /// What surrounds cells is filled from many threads, but as if triangles came one after the other.
    #[test]
    fn cells_know_their_triangles_in_order() {
        for (level, k) in [(3, 2), (2, 3), (4, FINE_CUTS)] {
            let mesh = SphereMesh::generate(level).cut(k);
            let (mut nbs, mut tris, mut areas, mut length) = (vec![Vec::new(); mesh.cell_count()], vec![Vec::new(); mesh.cell_count()], vec![0.0f32; mesh.cell_count()], 0.0f64);
            for (t, tri) in mesh.triangles.iter().enumerate() {
                let [a, b, c] = tri.map(|i| mesh.positions[i as usize]);
                length += f64::from((b - a).length());
                for s in 0..3 {
                    nbs[tri[s] as usize].push(tri[(s + 1) % 3]);
                    tris[tri[s] as usize].push(t as u32);
                    areas[tri[s] as usize] += 0.5 * (b - a).cross(c - a).length() / 3.0;
                }
            }
            assert!(mesh.areas == areas && mesh.avg_edge_rad == (length / mesh.triangles.len() as f64) as f32);
            assert!(mesh.neighbors == nbs.concat() && mesh.vertex_tris == tris.concat());
            assert!((0..nbs.len()).all(|i| mesh.neighbors_of(i) == nbs[i]) && mesh.vertex_tri_offsets == mesh.neighbor_offsets);
        }
    }

    #[test]
    fn cut_meshes_are_whole() {
        let old = SphereMesh::generate(4);
        let mesh = old.cut(FINE_CUTS);
        let k = FINE_CUTS as usize;
        let n = mesh.cell_count();
        assert_eq!(n, 10 * (16 * k).pow(2) + 2);
        assert_eq!(mesh.positions[..old.cell_count()], old.positions);
        let shares = (mesh.areas.iter().fold((f32::MAX, 0.0f32), |(a, b), &v| (a.min(v), b.max(v))), mesh.areas.iter().sum::<f32>());
        assert!((shares.1 / (4.0 * std::f32::consts::PI) - 1.0).abs() < 1e-3, "{shares:?}");
        assert!(shares.0 .1 < 2.2 * shares.0 .0, "{shares:?}");
        assert!((mesh.avg_edge_rad * k as f32 / old.avg_edge_rad - 1.0).abs() < 0.01);
        for i in 0..n {
            let around = mesh.neighbors_of(i);
            assert_eq!(around.len(), if i < 12 { 5 } else { 6 });
            for (at, &nb) in around.iter().enumerate() {
                assert!(!around[..at].contains(&nb) && mesh.neighbors_of(nb as usize).contains(&(i as u32)), "{i} & {nb}");
                assert!((mesh.positions[i] - mesh.positions[nb as usize]).length() < 1.4 * mesh.avg_edge_rad, "{i} & {nb}");
            }
            let tri = mesh.triangles[mesh.vertex_tris[mesh.vertex_tri_offsets[i] as usize] as usize];
            let [a, b, c] = tri.map(|i| mesh.positions[i as usize]);
            assert!(tri.contains(&(i as u32)) && (b - a).cross(c - a).dot(a) > 0.0);
        }
        for i in (0..n).step_by(7) {
            assert_eq!(mesh.nearest_cell(mesh.positions[i]), i);
        }
        for k in 0..300 {
            let dir = Vec3::from_lat_lon((k as f32 * 0.37).sin() * 1.57, k as f32 * 0.61);
            let far = |i: usize| (mesh.positions[i] - dir).length_sq();
            let (found, brute) = (mesh.nearest_cell(dir), (0..n).min_by(|&a, &b| far(a).total_cmp(&far(b))).unwrap());
            assert_eq!(far(found), far(brute), "{found} & {brute}");
        }
    }
}
