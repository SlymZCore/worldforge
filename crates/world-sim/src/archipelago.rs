//! Islands of the archipelagos painted on a sketch, laid out like those of Indonesia & Japan.
//!
//! - **An arc** first: above a sea floor that sinks, volcanoes line up in a string of long & narrow islands (Java,
//!   Flores, the Kurils) that bulges towards the ocean.
//! - **Fragments** behind it: blocks of a continent torn apart as the sea opened behind the arc (Japan left Asia 15 Ma
//!   ago), or the heights of a drowned one, whose shelf lies under less than 200 m of water (Borneo).
//! - **Crowds of small ones** everywhere: on Earth, the number of islands larger than A goes as A^-0.65 (Korcak's law,
//!   fitted from 1 to 100,000 km2). Those that a cell of the mesh cannot hold are shoals, whose tops the noise of the
//!   coast brings out of the sea.

use crate::drawing::EARTH_KM;
use crate::refine::held_freq;
use crate::volcanism::walk;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use world_core::math::{smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::rng::Rng64;
use world_core::{SphereMesh, WorldSeed};

/// Share of an archipelago that its islands take, before the noise of the coast adds about as much as a third of it:
/// 24 % for Indonesia with Borneo & New Guinea, 11 % for the Aegean.
const SHARE: f32 = 0.13;
/// Largest island: about Sulawesi, Java or Honshu (km2), or this share of all of them in a small archipelago.
const LARGEST: (f32, f32) = (190_000.0, 0.35);
const KORCAK: f32 = 0.65;
/// Smallest islands counted on when shoals are sown (km2).
const ISLET_KM2: f32 = 300.0;
/// Shoals sown for each islet expected: some bear several, others none.
const SHOALS: f32 = 0.7;
/// Wider archipelagos have several arcs, up to about twice as long as this (km).
const REACH_KM: f32 = 2200.0;
/// Width of the islands of an arc (km), and how far behind it others stand.
const ARC_KM: f32 = 120.0;
const BEHIND_KM: f32 = 190.0;
/// A cell this close to the coast, but at sea, is a shoal: nearer than the center of any cell can be (km).
pub const SHOAL_KM: f32 = 12.0;

// ---- Islands of the worlds on cells of 10 km, measured on those of Indonesia but New Guinea, Borneo & Sumatra ----
/// Share of an archipelago that they take: Indonesia has 47 larger than 1,000 km2 over 7.5 million km2.
const LAND: (f32, f32) = (0.06, 0.085);
/// Shares of the two largest ones in it (Java & Sulawesi, Honshu & Hokkaido, Luzon & Mindanao), and the most one takes (km2).
const FIRST: (f32, f32) = (0.30, 0.45);
const SECOND: (f32, f32) = (0.08, 0.28);
const FIRST_KM2: f32 = 190_000.0;
/// The others follow Korcak's law between these areas (km2).
const OTHERS_KM2: (f32, f32) = (150.0, 40_000.0);
/// Usual summit of an island of 10,000 km2, and the highest there may be (m): Java, Lombok, Sumatra & Honshu reach 3,700
/// to 3,800 m, Flores & Buru 2,400 m. Summits grow slowly with the area.
const SUMMIT_M: (f32, f32) = (2200.0, 3800.0);
const SUMMIT_POWER: f32 = 0.21;
/// Share of the islands made of limestone or sediment, that stay low, as Bangka, Belitung & Madura, and the largest of
/// them (km2).
const LOW_ISLES: f32 = 0.13;
const LOW_KM2: f32 = 15_000.0;
/// Slopes go on this far from the coast at most, on large islands (km).
const SLOPE_KM: f32 = 65.0;
/// Depth of gulfs, in half-widths of an island, for a noise that mostly stays within 0.2 of 0
const GULFS: f32 = 2.8;
/// No island in the list of `isle_of`
pub const NO_ISLE: u32 = u32::MAX;

/// An island, as a shape that any mesh can read: about an ellipse, bent like the arc it belongs to.
#[derive(Clone, Debug)]
pub struct Isle {
    pub center: Vec3,
    along: Vec3,
    /// Half of its length & of its width (km)
    pub half_km: (f32, f32),
    /// How far its ends fall aside, as the square of the distance to the middle (1/km)
    bend: f32,
    /// Altitude of its summit (m)
    pub summit_m: f32,
}

impl Isle {
    /// Distance to its coast, were it smooth, positive inside (km).
    pub fn inside_km(&self, p: Vec3) -> f32 {
        let q = p * (EARTH_KM / p.dot(self.center).max(0.1));
        let (x, y) = (q.dot(self.along), q.dot(self.center.cross(self.along)));
        let (a, b) = self.half_km;
        let y = y + self.bend * x * x;
        let (far, slope) = ((x / a).hypot(y / b), (x / (a * a)).hypot(y / (b * b)));
        if slope < 1.0e-9 { b } else { far * (1.0 - far) / slope }
    }

    /// Point of its smooth coast, `out_km` further away.
    fn coast(&self, turn: f32, out_km: f32) -> Vec3 {
        let (x, y) = (turn.cos() * (self.half_km.0 + out_km), turn.sin() * (self.half_km.1 + out_km));
        (self.center * EARTH_KM + self.along * x + self.center.cross(self.along) * (y - self.bend * x * x)).normalize()
    }

    /// Whether it may come within `km` of `p`.
    fn near(&self, p: Vec3, km: f32) -> bool {
        (p - self.center).length() * EARTH_KM < self.half_km.0 + km
    }
}

/// Lays out the islands of every painted patch, and the arcs that they follow. `ground_km` is the distance to the edge of
/// the land that was drawn, negative outside of it.
pub fn plan(mesh: &SphereMesh, seed: WorldSeed, painted: &[Vec<usize>], ground_km: &[f32]) -> (Vec<Isle>, Vec<Arc>) {
    let mut rng = seed.stage("archipelagos");
    let (mut isles, mut arcs) = (Vec::<Isle>::new(), Vec::new());
    for patch in painted {
        // Parts with an arc each, the widest first, and the cells inside each one
        let mut parts = swarms(mesh, patch);
        parts.sort_by_key(|cells| Reverse(cells.len()));
        let mut part_of = vec![usize::MAX; ground_km.len()];
        parts.iter().enumerate().for_each(|(k, cells)| cells.iter().for_each(|&i| part_of[i] = k));
        let layouts: Vec<Layout> = parts.iter().map(|cells| Layout::of(mesh, cells, ground_km, &mut rng)).collect();
        for (k, layout) in layouts.iter().enumerate() {
            let inside: Vec<bool> = part_of.iter().map(|&p| p == k).collect();
            arcs.push(layout.arc(mesh, &inside));
        }
        let first = isles.len();
        for (n, wanted) in areas(&mut rng, cell_km2(mesh) * patch.len() as f32).into_iter().enumerate() {
            // The largest ones stand apart, the others anywhere.
            let k = if n < 2 { n % parts.len() } else { part_of[patch[(rng.next_f32() * patch.len() as f32) as usize]] };
            // Where there is no room left, a smaller one may still do.
            let isle = (0..160).find_map(|t| {
                let isle = layouts[k].isle(mesh, &parts[k], &isles[first..], wanted * 0.75f32.powi(t / 40), &mut rng);
                let steps = if isle.half_km.0 > 60.0 { 24 } else { 10 };
                let room_km = |o: &Isle| 16.0 + 0.32 * (isle.half_km.1 + o.half_km.1).min(130.0);
                let around: Vec<&Isle> = isles.iter().filter(|o| o.near(isle.center, isle.half_km.0 + room_km(o))).collect();
                let free = (0..steps).map(|k| isle.coast(k as f32 * std::f32::consts::TAU / steps as f32, 0.0)).chain([isle.center]).all(|p| {
                    let i = mesh.nearest_cell(p);
                    part_of[i] < parts.len() && ground_km[i] < -45.0 && around.iter().all(|o| o.inside_km(p) < -room_km(o))
                });
                free.then_some(isle)
            });
            isles.extend(isle);
        }
    }
    (isles, arcs)
}

/// Areas of the islands of an archipelago of `painted` km2, the largest first (km2).
fn areas(rng: &mut Rng64, painted: f32) -> Vec<f32> {
    let total = painted * rng.range_f32(LAND.0, LAND.1);
    let first = (total * rng.range_f32(FIRST.0, FIRST.1)).min(FIRST_KM2);
    let second = (total * rng.range_f32(SECOND.0, SECOND.1)).min(0.8 * first);
    let (least, most) = (OTHERS_KM2.0, second.clamp(1.01 * OTHERS_KM2.0, OTHERS_KM2.1));
    let mut left = total - first - second;
    let mut all = vec![first, second];
    while left > 0.0 {
        let area = least * (1.0 - rng.next_f32() * (1.0 - (least / most).powf(KORCAK))).powf(-1.0 / KORCAK);
        left -= area;
        all.push(area);
    }
    all.retain(|&a| a >= least);
    all.sort_by(|a, b| b.total_cmp(a));
    all
}

/// The island that each cell belongs to, or `NO_ISLE`, among the cells that are `free`. Coasts are ragged, and stand
/// `more_km` further out.
pub fn isle_of(mesh: &SphereMesh, seed: WorldSeed, isles: &[Isle], more_km: f32, free: impl Fn(usize) -> bool + Sync) -> Vec<u32> {
    let rough = Noise3D::new(seed.stage_u64("drawing_islands"));
    // From the middle of each one, as far as its coast may go
    let found: Vec<Vec<(usize, f32)>> = isles
        .par_iter()
        .map(|isle| {
            // Gulfs & peninsulas about as wide as half of the island
            let wide_km = isle.half_km.1.min(70.0);
            let folds = (EARTH_KM / (2.6 * wide_km)).clamp(35.0, 200.0);
            let reach_km = 0.5 * GULFS * wide_km + more_km + mesh.avg_edge_rad * EARTH_KM;
            let start = mesh.nearest_cell(isle.center);
            let (mut cells, mut seen, mut own) = (vec![start], HashSet::from([start]), Vec::new());
            while let Some(i) = cells.pop() {
                let p = mesh.positions[i];
                let inside_km = isle.inside_km(p);
                if inside_km < -reach_km && i != start {
                    continue;
                }
                let depth_km = inside_km + more_km + GULFS * wide_km * rough.fbm(p + isle.center, 4, folds, 2.1, 0.55);
                if depth_km > 0.0 && free(i) {
                    own.push((i, depth_km));
                }
                cells.extend(mesh.neighbors_of(i).iter().map(|&nb| nb as usize).filter(|&nb| seen.insert(nb)));
            }
            own
        })
        .collect();
    // Where two of them overlap, a cell goes to the one whose coast is further.
    let mut best = vec![(0.0f32, NO_ISLE); mesh.cell_count()];
    for (k, own) in found.iter().enumerate() {
        for &(i, depth_km) in own {
            if depth_km > best[i].0 {
                best[i] = (depth_km, k as u32);
            }
        }
    }
    best.into_iter().map(|b| b.1).collect()
}

/// Distance to the closest island, were its coast smooth, positive inside (km).
pub fn isle_km(mesh: &SphereMesh, isles: &[Isle]) -> Vec<f32> {
    let far = -1.0e4f32;
    mesh.positions.par_iter().map(|&p| isles.iter().filter(|o| o.near(p, 400.0)).map(|o| o.inside_km(p)).fold(far, f32::max)).collect()
}

/// Cells along the crest of an arc from one end to the other, each with the direction of the ocean it bulges towards.
pub type Arc = Vec<(usize, Vec3)>;

/// Shape of the arc of an archipelago, on the plane that touches the planet in its middle.
struct Layout {
    center: Vec3,
    along: Vec3,
    out: Vec3,
    half_km: f32,
    crest_km: f32,
    /// The arc falls behind its middle as the square of the distance to it.
    bend: f32,
}

impl Layout {
    fn of(mesh: &SphereMesh, cells: &[usize], ground_km: &[f32], rng: &mut Rng64) -> Self {
        let center = cells.iter().fold(Vec3::ZERO, |s, &i| s + mesh.positions[i]).normalize();
        let (east, north) = center.tangent_basis();
        let (mut xx, mut xy, mut yy) = (0.0f32, 0.0f32, 0.0f32);
        for &i in cells {
            let (x, y) = (mesh.positions[i].dot(east), mesh.positions[i].dot(north));
            (xx, xy, yy) = (xx + x * x, xy + x * y, yy + y * y);
        }
        let turn = 0.5 * (2.0 * xy).atan2(xx - yy);
        let along = east * turn.cos() + north * turn.sin();
        let mut out = center.cross(along) * if rng.next_f32() < 0.5 { 1.0 } else { -1.0 };
        let half = |way: Vec3| {
            let square: f32 = cells.iter().map(|&i| mesh.positions[i].dot(way).powi(2)).sum();
            2.0 * EARTH_KM * (square / cells.len() as f32).sqrt()
        };
        let (half_km, width_km) = (half(along), half(out));
        // The ocean lies on the side of the arc where continents are the furthest.
        let ground = |way: Vec3| ground_km[mesh.nearest_cell(walk(center, way, (width_km + 300.0) / EARTH_KM))];
        if ground(-out) < ground(out) {
            out = -out;
        }
        let bend = width_km * rng.range_f32(0.45, 0.9) / half_km.powi(2).max(1.0);
        Self { center, along, out, half_km, crest_km: 0.5 * width_km, bend }
    }

    /// Distance along the arc from its middle, and beyond it, towards the ocean (km).
    fn locate(&self, p: Vec3) -> (f32, f32) {
        let p = p * (EARTH_KM / p.dot(self.center).max(0.1));
        let x = p.dot(self.along);
        let slope = 2.0 * self.bend * x;
        (x, (p.dot(self.out) - self.crest_km + self.bend * x * x) / slope.hypot(1.0))
    }

    /// Point of the arc `x` km away from its middle, direction of the arc & of the ocean there.
    fn at(&self, x: f32) -> (Vec3, Vec3, Vec3) {
        let p = self.center * EARTH_KM + self.along * x + self.out * (self.crest_km - self.bend * x * x);
        let slope = 2.0 * self.bend * x;
        (p.normalize(), (self.along - self.out * slope).normalize(), (self.out + self.along * slope).normalize())
    }
}

impl Layout {
    /// Cells of the arc inside its patch.
    fn arc(&self, mesh: &SphereMesh, inside: &[bool]) -> Arc {
        let mut arc: Arc = Vec::new();
        let step_km = 0.5 * mesh.avg_edge_rad * EARTH_KM;
        let steps = (1.2 * self.half_km / step_km) as i32;
        for (p, _, out) in (-steps..=steps).map(|k| self.at(k as f32 * step_km)) {
            let i = mesh.nearest_cell(p);
            if inside[i] && arc.last().is_none_or(|&(last, _)| last != i) {
                arc.push((i, out));
            }
        }
        arc
    }

    /// An island of `km2` at random: long & narrow on the arc, of any shape behind it, or a small one beside another.
    fn isle(&self, mesh: &SphereMesh, cells: &[usize], others: &[Isle], km2: f32, rng: &mut Rng64) -> Isle {
        let (place, small) = (rng.next_f32(), km2 < 4000.0);
        let half = |long: f32| { let wide = (km2 / (std::f32::consts::PI * long)).sqrt(); (long * wide, wide) };
        let moved = |p: Vec3, way: Vec3, km: f32| (p * EARTH_KM + way * km).normalize();
        let (center, along, half_km, bend);
        if place < if small { 0.45 } else { 0.62 } {
            let (a, b) = half(if small { rng.range_f32(1.6, 4.5) } else { rng.range_f32(4.0, 8.0) });
            let long = a.min(0.9 * self.half_km);
            half_km = (long, a * b / long);
            let x = rng.range_f32(-1.0, 1.0) * (self.half_km - 0.7 * half_km.0).max(0.0);
            let (p, way, out) = self.at(x);
            center = moved(p, out, rng.range_f32(-28.0, 12.0));
            along = (way - center * way.dot(center)).normalize();
            let side = if center.cross(along).dot(out) > 0.0 { 1.0 } else { -1.0 };
            bend = side * self.bend / (1.0 + (2.0 * self.bend * x).powi(2)).powf(1.5);
        } else {
            half_km = half(if small { rng.range_f32(1.2, 4.0) } else { rng.range_f32(1.7, 4.5) });
            let beside = small && !others.is_empty() && place < 0.80;
            center = if beside {
                let other = &others[((rng.next_f32().powf(1.5)) * others.len() as f32) as usize];
                other.coast(rng.range_f32(0.0, std::f32::consts::TAU), half_km.0 + rng.range_f32(14.0, 70.0))
            } else {
                moved(mesh.positions[cells[(rng.next_f32() * cells.len() as f32) as usize]], rng.unit_sphere(), 40.0)
            };
            let way = self.at(self.locate(center).0).1;
            let way = (way - center * way.dot(center)).normalize();
            let turn = rng.range_f32(-0.7, 0.7);
            along = way * turn.cos() + center.cross(way) * turn.sin();
            bend = rng.range_f32(-0.35, 0.35) / half_km.0;
        }
        let luck = rng.next_f32() + rng.next_f32() + rng.next_f32() - 1.5;
        let usual_m = SUMMIT_M.0 * (km2 / 1.0e4).powf(SUMMIT_POWER) * (0.7 * luck).exp();
        // A cone of 150 km2 cannot stand higher than 2000 m (Sangeang, Tidore), one of 4500 km2 than Lombok.
        let most_m = (SUMMIT_M.1 * (km2 / 4500.0).powf(0.19).min(1.0)) * rng.range_f32(0.85, 1.0);
        let low = if rng.next_f32() < LOW_ISLES && km2 < LOW_KM2 { rng.range_f32(0.2, 0.4) } else { 1.0 };
        Isle { center, along, half_km, bend, summit_m: usual_m.min(most_m) * low }
    }
}

/// Raises the islands of every painted patch on cells of 60 km, and gives the arcs that they follow.
pub fn lay(mesh: &SphereMesh, seed: WorldSeed, patches: &[Vec<usize>], ground_km: &[f32], land: &mut [bool]) -> Vec<Arc> {
    let mut rng = seed.stage("archipelagos");
    let rough = Noise3D::new(seed.stage_u64("drawing_islands"));
    let cell_km2 = cell_km2(mesh);
    let mut arcs = Vec::new();
    for cells in patches.iter().flat_map(|p| swarms(mesh, p)) {
        let layout = Layout::of(mesh, &cells, ground_km, &mut rng);
        let mut inside = vec![false; land.len()];
        cells.iter().for_each(|&i| inside[i] = true);

        let arc = layout.arc(mesh, &inside);
        let crest: Vec<usize> = arc.iter().map(|a| a.0).collect();
        let behind: Vec<usize> = cells.iter().copied().filter(|&i| layout.locate(mesh.positions[i]).1 < -BEHIND_KM).collect();

        // The largest first, while there is room. Those that find none are cut in two.
        let mut left: BinaryHeap<usize> = sizes(&mut rng, SHARE * cell_km2 * cells.len() as f32, cell_km2).iter().map(|a| (a / cell_km2).round().max(1.0) as usize).collect();
        while let Some(size) = left.pop() {
            let km2 = size as f32 * cell_km2;
            let mut spots = [(&crest, true), (&behind, false)];
            if rng.next_f32() < 0.5 {
                spots.reverse();
            }
            let isle = spots.into_iter().filter(|(s, _)| !s.is_empty()).find_map(|(spots, on_arc)| {
                (0..24).find_map(|_| {
                    let start = spots[(rng.next_f32() * spots.len() as f32) as usize];
                    let from = mesh.positions[start];
                    let (x, beyond_km) = layout.locate(from);
                    let way = layout.at(x).1;
                    // Long & narrow along the arc, of any shape behind it
                    let (stretch, turn, ragged) = if on_arc {
                        ((km2 / (km2 / 3.5).min(ARC_KM * ARC_KM)).sqrt(), 0.0, 0.5)
                    } else {
                        (rng.range_f32(1.0, 1.6), rng.range_f32(-0.7, 0.7), 1.6)
                    };
                    let cost = |i: usize| {
                        let p = mesh.positions[i];
                        let (l, b) = ((p - from).dot(way) * EARTH_KM, layout.locate(p).1 - beyond_km);
                        let (l, b) = (l * turn.cos() + b * turn.sin(), b * turn.cos() - l * turn.sin());
                        (l / stretch).hypot(b * stretch) * (1.0 + ragged * rough.fbm(p, 3, 24.0, 2.1, 0.6)).max(0.2)
                    };
                    // Straits are two cells wide: the noise of the coast fills narrower ones.
                    let clear = |i: usize| !land[i] && mesh.neighbors_of(i).iter().all(|&nb| !land[nb as usize]);
                    let free = |i: usize| inside[i] && clear(i) && mesh.neighbors_of(i).iter().all(|&nb| clear(nb as usize));
                    grow(mesh, start, size, cost, free)
                })
            });
            match isle {
                Some(isle) => isle.into_iter().for_each(|i| land[i] = true),
                None if size > 1 => left.extend([size / 2, size - size / 2]),
                None => {}
            }
        }
        arcs.push(arc);
    }
    arcs
}

/// Sows shoals that become the islets of the archipelagos: a cell where `shore_km` is closer to 0 than [`SHOAL_KM`].
/// They stand on the `crust` of the archipelago, in swarms, mostly along the arcs, `arc_km` away, and around islands.
pub fn sow_shoals(mesh: &SphereMesh, seed: WorldSeed, painted: &[Vec<usize>], crust: &[bool], arc_km: &[f32], shore_km: &mut [f32]) {
    let mut rng = seed.stage("archipelago_shoals");
    let swarm = Noise3D::new(seed.stage_u64("archipelago_shoals"));
    for patch in painted {
        let by_land = |i: usize, shore_km: &[f32]| shore_km[i] > 0.0 || mesh.neighbors_of(i).iter().any(|&nb| shore_km[nb as usize] > 0.0);
        let isles = isles_of(mesh, patch, shore_km);
        let wanted = SHOALS * isles as f32 * ((cell_km2(mesh) / ISLET_KM2).powf(KORCAK) - 1.0);
        // Draws them at random, the likeliest first.
        let mut rank: Vec<(f32, usize)> = patch
            .iter()
            .filter(|&&i| crust[i] && !by_land(i, shore_km))
            .map(|&i| {
                let near = 0.04 + 2.0 * (-(arc_km[i] / 60.0).powi(2)).exp() + (shore_km[i] / 90.0).exp();
                let likely = near * (9.0 * swarm.fbm(mesh.positions[i], 3, 12.0, 2.1, 0.6)).exp();
                (-(1.0 - rng.next_f32()).ln() / likely, i)
            })
            .collect();
        rank.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        for (_, i) in rank.into_iter().take(wanted.round() as usize) {
            shore_km[i] = -rng.range_f32(0.05, 0.9) * SHOAL_KM;
        }
    }
}

/// Gives each island mountains of its own. `of` tells the island of each cell of land, `shore_km` how far the coast is.
/// For cells of 10 km: wider ones only know the mean altitude of an island, or of several.
pub fn raise_isles(mesh: &SphereMesh, seed: WorldSeed, isles: &[Isle], of: &[u32], shore_km: &[f32], volcano_m: &[f32], elevation_m: &mut [f32]) {
    let folds = Noise3D::new(seed.stage_u64("archipelago_ranges"));
    let limit = held_freq(mesh.avg_edge_rad);
    let mut cells: Vec<Vec<usize>> = vec![Vec::new(); isles.len()];
    for i in (0..of.len()).filter(|&i| of[i] != NO_ISLE) {
        cells[of[i] as usize].push(i);
    }
    for (isle, cells) in isles.iter().zip(&cells) {
        let inland_km = cells.iter().map(|&i| shore_km[i]).fold(0.0, f32::max);
        // Plains along the coast, then ranges with valleys & basins between them.
        let shape: Vec<f32> = cells
            .par_iter()
            .map(|&i| {
                let range = folds.ridged_band(mesh.positions[i], 4, 52.0, 2.1, 0.55, limit);
                (shore_km[i] / inland_km.clamp(1.0, SLOPE_KM)).clamp(0.0, 1.0).powf(1.2) * (0.12 + 0.88 * smoothstep(0.25, 0.85, range))
            })
            .collect();
        let highest = shape.iter().copied().fold(1.0e-3, f32::max);
        for (&i, s) in cells.iter().zip(&shape) {
            let raised_m = (worn(cells.len() as f32 * cell_km2(mesh)) * isle.summit_m).min(SUMMIT_M.1) * s / highest;
            let h = &mut elevation_m[i];
            *h = if volcano_m[i] > 300.0 { h.max(raised_m) } else { h.min(120.0) + raised_m };
        }
    }
}

/// How much higher than its summit an island must be before rain wears it & the maps add their crests: on 500 islands,
/// 2.7 times for those of 150 km2, 0.7 times for the largest.
fn worn(km2: f32) -> f32 {
    (1.0e4 / km2).powf(0.23).clamp(0.7, 2.7)
}

/// How many separate lands a patch holds.
fn isles_of(mesh: &SphereMesh, patch: &[usize], shore_km: &[f32]) -> usize {
    let land: std::collections::HashSet<usize> = patch.iter().copied().filter(|&i| shore_km[i] > 0.0).collect();
    let mut seen = std::collections::HashSet::new();
    let mut count = 0;
    for &i in patch.iter().filter(|i| land.contains(i)) {
        if !seen.insert(i) {
            continue;
        }
        count += 1;
        let mut next = vec![i];
        while let Some(i) = next.pop() {
            next.extend(mesh.neighbors_of(i).iter().map(|&nb| nb as usize).filter(|nb| land.contains(nb) && seen.insert(*nb)));
        }
    }
    count
}

fn cell_km2(mesh: &SphereMesh) -> f32 {
    4.0 * std::f32::consts::PI * EARTH_KM * EARTH_KM / mesh.cell_count() as f32
}

/// Parts of a patch small enough to have one arc each.
fn swarms(mesh: &SphereMesh, patch: &[usize]) -> Vec<Vec<usize>> {
    let at = |i: usize| mesh.positions[i];
    let mut centers = vec![patch.iter().fold(Vec3::ZERO, |s, &i| s + at(i)).normalize()];
    let mut near: Vec<f32> = patch.iter().map(|&i| at(i).dot(centers[0])).collect();
    let reach = (REACH_KM / EARTH_KM).cos();
    while let Some(k) = (0..near.len()).min_by(|&a, &b| near[a].total_cmp(&near[b])).filter(|&k| near[k] < reach) {
        let center = at(patch[k]);
        centers.push(center);
        near.iter_mut().zip(patch).for_each(|(n, &i)| *n = n.max(at(i).dot(center)));
    }
    // Even them out.
    let mut parts = Vec::new();
    for _ in 0..4 {
        parts = vec![Vec::new(); centers.len()];
        for &i in patch {
            let k = (0..centers.len()).max_by(|&a, &b| at(i).dot(centers[a]).total_cmp(&at(i).dot(centers[b]))).unwrap();
            parts[k].push(i);
        }
        parts.retain(|p: &Vec<usize>| !p.is_empty());
        centers = parts.iter().map(|p| p.iter().fold(Vec3::ZERO, |s, &i| s + at(i)).normalize()).collect();
    }
    parts
}

/// Areas drawn from Korcak's law, from `least` up, until they make `total` (km2).
fn sizes(rng: &mut Rng64, total: f32, least: f32) -> Vec<f32> {
    let most = (LARGEST.1 * total).min(LARGEST.0).max(least);
    let mut left = total;
    std::iter::from_fn(|| {
        let area = least * (1.0 - rng.next_f32() * (1.0 - (least / most).powf(KORCAK))).powf(-1.0 / KORCAK);
        let more = left > 0.0;
        left -= area;
        more.then_some(area)
    })
    .collect()
}

/// The `size` cells around `start` that cost the least, all in one piece, if that many are free.
fn grow(mesh: &SphereMesh, start: usize, size: usize, cost: impl Fn(usize) -> f32, free: impl Fn(usize) -> bool) -> Option<Vec<usize>> {
    if !free(start) {
        return None;
    }
    let mut seen = vec![start];
    let mut next = BinaryHeap::from([Reverse((0u32, start))]);
    let mut isle = Vec::with_capacity(size);
    while isle.len() < size {
        let Reverse((_, i)) = next.pop()?;
        isle.push(i);
        for &nb in mesh.neighbors_of(i) {
            let v = nb as usize;
            if !seen.contains(&v) && free(v) {
                seen.push(v);
                next.push(Reverse(((16.0 * cost(v)) as u32, v)));
            }
        }
    }
    Some(isle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{patches, Drawing};
    use crate::tectonics::{run_elevation_phase1, run_tectonics_phase1};
    use crate::{volcanism, WorldPipeline};
    use world_core::sketch::{Sketch, Zone};
    use world_core::WorldParams;

    /// The islands of a world on cells of 10 km compare with those of Indonesia: a few large ones, many small ones, long
    /// ones on the arcs, mountains that grow with them.
    #[test]
    fn islands_look_like_those_of_indonesia() {
        let mesh = SphereMesh::generate(7);
        let sketch = Sketch::draw(2048, 1024, 0.25, zone);
        let (mut all, mut land_km2) = (Vec::new(), 0.0);
        for seed in ["terra-001", "alpha", "beta"] {
            let isles = crate::drawing::isles(&mesh, WorldSeed::from_str(seed), &sketch);
            // Straits stay open.
            for (k, a) in isles.iter().enumerate() {
                assert!(isles[..k].iter().all(|b| b.inside_km(a.center) < -10.0), "{seed}: an island stands on another one");
            }
            let km2 = |o: &Isle| std::f32::consts::PI * o.half_km.0 * o.half_km.1;
            land_km2 += isles.iter().map(km2).sum::<f32>();
            all.extend(isles.iter().map(|o| (km2(o), o.half_km.0 / o.half_km.1, o.summit_m)));
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let larger = |km2: f32| all.iter().filter(|o| o.0 > km2).count() as f32 / 3.0;
        let mid = |least: f32, most: f32, f: &dyn Fn(&(f32, f32, f32)) -> f32| {
            let mut v: Vec<f32> = all.iter().filter(|o| o.0 >= least && o.0 < most).map(f).collect();
            v.sort_by(f32::total_cmp);
            v[v.len() / 2]
        };
        println!("{land_km2:.0} km2, {:.0} islands, {:.0} > 1000 km2, {:.0} > 10,000, largest {:.0}", larger(0.0), larger(1000.0), larger(10_000.0), all[0].0);
        println!("length / width {:.1} & {:.1}, summits {:.0} & {:.0} m", mid(3000.0, 1e6, &|o| o.1), mid(0.0, 3000.0, &|o| o.1), mid(8000.0, 1e6, &|o| o.2), mid(0.0, 1000.0, &|o| o.2));
        assert!((20.0..75.0).contains(&larger(1000.0)) && (3.0..16.0).contains(&larger(10_000.0)) && all[0].0 > 60_000.0);
        assert!(larger(0.0) > 2.0 * larger(1000.0), "few small islands");
        assert!(mid(3000.0, 1e6, &|o| o.1) > 2.8, "round islands");
        assert!((1500.0..3000.0).contains(&mid(8000.0, 1e6, &|o| o.2)) && (500.0..1500.0).contains(&mid(0.0, 1000.0, &|o| o.2)));
        assert!(all.iter().all(|o| o.2 <= SUMMIT_M.1));
    }

    /// One archipelago as wide as Indonesia, one stroke of the default brush, and a continent.
    fn zone(p: Vec3) -> Zone {
        let (lat, lon) = p.to_lat_lon();
        let (lat, lon) = (lat.to_degrees(), lon.to_degrees());
        let oval = |la: f32, lo: f32, h: f32, w: f32| ((lat - la) / h).powi(2) + ((lon - lo) / w).powi(2) < 1.0;
        if oval(0.0, 0.0, 9.0, 22.0) || oval(-30.0, -60.0, 5.4, 6.2) {
            Zone::Islands
        } else if oval(20.0, 100.0, 30.0, 35.0) {
            Zone::Land
        } else {
            Zone::Sea
        }
    }

    #[test]
    fn archipelagos_hold_few_large_islands_and_many_small_ones() {
        let mesh = SphereMesh::generate(7);
        let sketch = Sketch::draw(1024, 512, 0.25, zone);
        for seed in ["terra-001", "gamma", "zephyr", "alpha", "orion", "aethel"] {
            let d = Drawing::read(&mesh, WorldSeed::from_str(seed), &sketch, false);
            let near = |i: usize, lat: f32, lon: f32, km: f32| (mesh.positions[i] - Vec3::from_lat_lon(lat.to_radians(), lon.to_radians())).length() * EARTH_KM < km;
            for (lat, lon, km, painted_km2, least) in [(0.0, 0.0, 2900.0, 7.7e6, 25), (-30.0, -60.0, 900.0, 1.13e6, 4)] {
                let inside = |i: usize| near(i, lat, lon, km);
                let isles: Vec<f32> = patches(&mesh, |i| inside(i) && d.shore_km[i] > 0.0).iter().map(|p| p.len() as f32 * cell_km2(&mesh)).collect();
                let (total, largest) = (isles.iter().sum::<f32>(), isles.iter().copied().fold(0.0, f32::max));
                let shoals = (0..mesh.cell_count()).filter(|&i| inside(i) && d.shore_km[i] <= 0.0 && d.shore_km[i] > -SHOAL_KM).count();
                println!("{seed}: {} islands, {:.0} % of the archipelago, the largest of {largest:.0} km2, {shoals} shoals", isles.len(), 100.0 * total / painted_km2);
                assert!((0.08..0.19).contains(&(total / painted_km2)), "{seed}: {total} km2 of islands");
                assert!(largest < 1.05 * LARGEST.0 && largest < 0.5 * total, "{seed}: an island of {largest} km2 out of {total}");
                assert!(isles.len() >= least && shoals > isles.len(), "{seed}: {} islands & {shoals} shoals", isles.len());
                // Half of the islands are smaller than a tenth of the largest one allowed.
                assert!(2 * isles.iter().filter(|&&a| a < 0.1 * LARGEST.0).count() > isles.len(), "{seed}: {isles:?}");
            }
        }
    }

    #[test]
    fn arcs_of_archipelagos_bear_volcanoes_along_a_trench() {
        std::thread::scope(|s| {
            for seed in ["terra-001", "gamma", "alpha"] {
                s.spawn(move || {
                    let mut p = WorldParams::from_preset("terrestre", seed);
                    p.tectonics.drift_myr = 0.0;
                    p.sketch = Some(Sketch::draw(1024, 512, 0.25, zone));
                    let w = WorldPipeline::new().generate(p);
                    let near = |p: Vec3| p.dot(Vec3::from_lat_lon(0.0, 0.0)) > (2900.0 / EARTH_KM).cos();
                    let fuming = volcanism::sites(&w).iter().filter(|s| near(s.pos) && s.setting == volcanism::Setting::Arc).count();
                    let deepest = (0..w.mesh.cell_count()).filter(|&i| near(w.mesh.positions[i])).map(|i| w.tectonics.trench_depth_m[i]).fold(0.0, f32::min);
                    println!("{seed}: {fuming} volcanoes, trench {deepest:.0} m");
                    assert!(fuming >= 15 && deepest < -1500.0, "{seed}: {fuming} volcanoes, trench of {deepest} m");
                });
            }
        });
    }

    #[test]
    fn arcs_of_the_open_ocean_are_strings_of_islands() {
        let mesh = SphereMesh::generate(7);
        std::thread::scope(|s| {
            for seed in ["terra-001", "gamma", "zephyr", "alpha"] {
                let mesh = &mesh;
                s.spawn(move || {
                    let (params, world_seed) = (WorldParams::from_preset("terrestre", seed), WorldSeed::from_str(seed));
                    let tec = run_tectonics_phase1(mesh, world_seed, &params);
                    let h = run_elevation_phase1(mesh, world_seed, &params, &tec).elevation_m;
                    let isles = patches(mesh, |i| h[i] > 0.0 && !tec.is_continental[i] && tec.hotspot_lift_m[i] < 300.0);
                    let mut km2: Vec<f32> = isles.iter().map(|p| p.len() as f32 * cell_km2(mesh)).collect();
                    km2.sort_by(|a, b| b.total_cmp(a));
                    println!("{seed}: {} islands of the ocean, {:?} km2", km2.len(), &km2[..km2.len().min(6)]);
                    assert!(km2.len() >= 5 && km2[0] < 100_000.0, "{seed}: {} islands of the ocean, the largest of {} km2", km2.len(), km2[0]);
                });
            }
        });
    }
}
