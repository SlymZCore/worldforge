//! Fault lines of the sea floor.
//!
//! The simulation knows plate boundaries at the scale of a cell (~60 km), which can only make a
//! blurred dent. Here boundaries become continuous lines, so that trenches are drawn as deep
//! narrow gashes, spreading ridges as a rift between two crests, and transform faults as scarps.

use std::collections::HashMap;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::{BoundaryType, SphereMesh, TectonicState};

/// Half-width of a trench, of a ridge crest and of a transform groove, in radians (~6400 km/rad).
const TRENCH: f32 = 0.0085;
const RIDGE: f32 = 0.0120;
const RIFT: f32 = 0.0030;
const GROOVE: f32 = 0.0026;
/// Passes that iron out the zigzags left by the mesh.
const SMOOTHING: usize = 14;

/// Strength of each kind of fault, in `[0, 1]`.
#[derive(Clone, Copy, Debug, Default)]
struct Kind {
    trench: f32,
    ridge: f32,
    /// Valley along the axis of ridges that spread slowly; fast ones have none.
    rift: f32,
    transform: f32,
}

#[derive(Clone, Copy, Debug)]
struct Segment {
    a: Vec3,
    b: Vec3,
    kind_a: Kind,
    kind_b: Kind,
}

#[derive(Clone, Debug)]
pub struct FaultMap {
    segments: Vec<Segment>,
    /// Segments around cell `i` are `index[offsets[i]..offsets[i + 1]]`.
    offsets: Vec<u32>,
    index: Vec<u32>,
    cell_rad: f32,
}

impl Kind {
    /// `lively` in `[0, 1]` varies along the boundary: trenches & scarps come in segments a few
    /// thousand km long at most, not as one line around the planet.
    fn between(tec: &TectonicState, i: usize, j: usize, lively: f32) -> Self {
        let mut kind = Self::default();
        for c in [i, j] {
            let stress = tec.boundary_stress[c].abs();
            match tec.boundary_type[c] {
                BoundaryType::SubductionOceanic | BoundaryType::SubductionContinental => {
                    kind.trench = kind.trench.max(smoothstep(0.08, 0.55, stress) * lively);
                }
                BoundaryType::MidOceanRidge | BoundaryType::ContinentalRift => {
                    kind.ridge = kind.ridge.max(smoothstep(0.02, 0.35, stress));
                    kind.rift = kind.rift.max((1.0 - smoothstep(0.25, 0.70, stress)) * (0.25 + 0.75 * lively));
                }
                BoundaryType::Transform => {
                    kind.transform = kind.transform.max(smoothstep(0.10, 0.80, tec.shear_stress[c]) * lively);
                }
                BoundaryType::Collision | BoundaryType::None => {}
            }
        }
        kind
    }

    fn mix(a: Self, b: Self, t: f32) -> Self {
        Self {
            trench: lerp(a.trench, b.trench, t),
            ridge: lerp(a.ridge, b.ridge, t),
            rift: lerp(a.rift, b.rift, t),
            transform: lerp(a.transform, b.transform, t),
        }
    }
}

impl FaultMap {
    pub fn build(mesh: &SphereMesh, tec: &TectonicState) -> Self {
        let plate = |i: u32| tec.plate_id[i as usize];
        let along = Noise3D::new(0x5EA_F1008);
        // Points of the lines: where they cross an edge of the mesh, or where three plates meet.
        let mut points: Vec<Vec3> = Vec::new();
        let mut kinds: Vec<Kind> = Vec::new();
        let mut on_edge: HashMap<(u32, u32), u32> = HashMap::new();
        let mut links: Vec<([u32; 2], [u32; 3])> = Vec::new();
        for tri in &mesh.triangles {
            let [a, b, c] = *tri;
            let mut cuts: Vec<u32> = Vec::with_capacity(3);
            for (i, j) in [(a, b), (b, c), (c, a)] {
                if plate(i) == plate(j) {
                    continue;
                }
                let (lo, hi) = (i.min(j), i.max(j));
                cuts.push(*on_edge.entry((lo, hi)).or_insert_with(|| {
                    let p = (mesh.positions[lo as usize] + mesh.positions[hi as usize]).normalize();
                    let lively = smoothstep(-0.22, 0.12, along.fbm(p, 2, 3.2, 2.0, 0.5));
                    points.push(p);
                    kinds.push(Kind::between(tec, lo as usize, hi as usize, lively));
                    points.len() as u32 - 1
                }));
            }
            match cuts[..] {
                [p, q] => links.push(([p, q], *tri)),
                [p, q, r] => {
                    let at = |k: u32| (points[k as usize], kinds[k as usize]);
                    let ((p0, k0), (p1, k1), (p2, k2)) = (at(p), at(q), at(r));
                    points.push((p0 + p1 + p2).normalize());
                    kinds.push(Kind::mix(Kind::mix(k0, k1, 0.5), k2, 0.33));
                    let center = points.len() as u32 - 1;
                    links.extend([p, q, r].map(|k| ([k, center], *tri)));
                }
                _ => {}
            }
        }
        // Real boundaries are smooth arcs: pull each point towards the middle of its neighbors.
        for _ in 0..SMOOTHING {
            let mut sum = vec![(Vec3::ZERO, 0.0f32); points.len()];
            for ([p, q], _) in &links {
                for (a, b) in [(p, q), (q, p)] {
                    let s = &mut sum[*a as usize];
                    *s = (s.0 + points[*b as usize], s.1 + 1.0);
                }
            }
            for (p, (s, count)) in points.iter_mut().zip(sum) {
                if count > 0.0 {
                    *p = (*p * 0.5 + s * (0.5 / count)).normalize();
                }
            }
        }

        let n = mesh.cell_count();
        let mut segments: Vec<Segment> = Vec::with_capacity(links.len());
        let mut owners: Vec<(u32, u32)> = Vec::new();
        for ([p, q], tri) in links {
            let (p, q) = (p as usize, q as usize);
            let (a, b) = (points[p], points[q]);
            // The line may have left its triangle: file it under the cells it crosses now.
            let mut cells: Vec<u32> = [a, b, (a + b) * 0.5]
                .into_iter()
                .map(|x| mesh.nearest_cell_from(x.normalize(), tri[0] as usize) as u32)
                .collect();
            cells.sort_unstable();
            cells.dedup();
            owners.extend(cells.into_iter().map(|c| (c, segments.len() as u32)));
            segments.push(Segment { a, b, kind_a: kinds[p], kind_b: kinds[q] });
        }
        owners.sort_unstable();
        let mut offsets = vec![0u32; n + 1];
        for &(c, _) in &owners {
            offsets[c as usize + 1] += 1;
        }
        for i in 0..n {
            offsets[i + 1] += offsets[i];
        }
        let index = owners.into_iter().map(|(_, s)| s).collect();
        Self { segments, offsets, index, cell_rad: mesh.avg_edge_rad }
    }

    /// Height added to the sea floor at `dir` by the faults around it, in meters (mostly
    /// negative). `nearest` is the mesh cell closest to `dir`, `nyquist` the finest visible noise.
    pub fn relief_m(&self, mesh: &SphereMesh, noise: &Noise3D, dir: Vec3, nearest: usize, nyquist: f32) -> f32 {
        let near = |cell: usize| {
            let own = std::iter::once(cell as u32);
            own.chain(mesh.neighbors_of(cell).iter().copied()).any(|c| self.around(c as usize).len() > 0)
        };
        if !near(nearest) {
            return 0.0;
        }
        // Natural lines waver; the shift stays on the sphere and well under a cell.
        let freq = 0.9 / self.cell_rad;
        let bend = |o: Vec3| noise.fbm_band(dir + o, 5, freq, 2.1, 0.42, nyquist);
        let shift = Vec3::new(
            bend(Vec3::new(6.2, 1.8, 9.3)),
            bend(Vec3::new(3.4, 7.7, 2.1)),
            bend(Vec3::new(8.8, 4.5, 5.6)),
        ) * (0.30 * self.cell_rad);
        let p = dir + (shift - dir * shift.dot(dir));

        // Broad shapes cannot reach further than the segments searched.
        let cap = 0.9 * self.cell_rad;
        let (mut trench, mut crest, mut rift, mut groove) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let center = mesh.nearest_cell_from(p, nearest);
        let cells = std::iter::once(center as u32).chain(mesh.neighbors_of(center).iter().copied());
        for c in cells {
            for &s in self.around(c as usize) {
                let (d, kind) = self.segments[s as usize].closest(p);
                // V-shaped gash with a narrow floor.
                let v = (1.0 - (d - 0.05 * TRENCH).max(0.0) / TRENCH.min(cap)).max(0.0);
                trench = trench.max(kind.trench * v.powf(1.5));
                crest = crest.max(kind.ridge * (1.0 - smoothstep(0.0, RIDGE.min(cap), d)));
                rift = rift.max(kind.ridge * kind.rift * (1.0 - smoothstep(0.0, RIFT, d)));
                groove = groove.max(kind.transform * (1.0 - smoothstep(0.0, GROOVE, d)));
            }
        }
        650.0 * crest - 1500.0 * rift - 4300.0 * trench - 500.0 * groove
    }

    fn around(&self, cell: usize) -> &[u32] {
        &self.index[self.offsets[cell] as usize..self.offsets[cell + 1] as usize]
    }
}

impl Segment {
    #[inline]
    fn closest(&self, p: Vec3) -> (f32, Kind) {
        let ab = self.b - self.a;
        let ap = p - self.a;
        let t = (ap.dot(ab) / ab.length_sq().max(1e-20)).clamp(0.0, 1.0);
        ((ap - ab * t).length(), Kind::mix(self.kind_a, self.kind_b, t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorldPipeline;
    use world_core::WorldParams;

    #[test]
    fn faults_are_narrow_continuous_and_deep() {
        let mut params = WorldParams::default();
        params.mesh.subdivision = 6;
        let w = WorldPipeline::new().generate(params);
        let (map, noise) = (&w.faults, Noise3D::new(5));
        // Nyquist 0 removes the wavering, leaving the exact lines.
        let at = |p: Vec3| map.relief_m(&w.mesh, &noise, p, w.mesh.nearest_cell(p), 0.0);

        let (mut deep, mut trenches) = (0, 0);
        for s in &map.segments {
            if s.kind_a.trench.min(s.kind_b.trench) < 0.6 {
                continue;
            }
            trenches += 1;
            let middle = ((s.a + s.b) * 0.5).normalize();
            deep += (at(middle) < -2000.0) as i32;
        }
        assert!(trenches > 50, "Expected trenches, got {trenches}");
        assert!(deep as f32 > 0.95 * trenches as f32, "{deep} deep out of {trenches}");

        // Every line goes on to the next triangle: each end is shared by another segment.
        let key = |v: Vec3| (v.x.to_bits(), v.y.to_bits(), v.z.to_bits());
        let mut ends = std::collections::HashMap::new();
        for s in &map.segments {
            *ends.entry(key(s.a)).or_insert(0) += 1;
            *ends.entry(key(s.b)).or_insert(0) += 1;
        }
        assert!(ends.values().all(|&count| count >= 2), "A fault line is interrupted");

        // Most of the globe is left untouched.
        let touched = (0..w.mesh.cell_count()).filter(|&i| at(w.mesh.positions[i]).abs() > 300.0).count();
        assert!((touched as f32) < 0.12 * w.mesh.cell_count() as f32, "Too wide: {touched} cells");
    }
}
