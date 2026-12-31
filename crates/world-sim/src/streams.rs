//! Brooks & small rivers inside one cell of the simulation.
//!
//! A cell spans ~60 km (or ~10 km, with springs half as far apart) and is by construction the catchment of the reaches that cross it. Its own
//! runoff has to reach them through a tree of streams: springs are scattered every ~10 km, and the
//! tree grows from the banks of the main river up to them. Flows add up at every confluence, so
//! that width, valley & slope follow the same laws as for large rivers, from a brook of 1 or 2 m
//! up to the river that collects them. Streams join at acute angles, pointing downstream.
//!
//! Trees only depend on the network, and are grown the first time their cell is looked at.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use crate::refine::BROAD_RAD;
use crate::rivers::calm_rad;
use world_core::math::Vec3;

/// Mean distance between springs, in cells.
pub(crate) const SPACING: f32 = 0.165;
/// Half-size of the square covered by the index of a tree, in cells, and squares along its side: fewer on fine cells,
/// where a few long streams pass near every square.
const EXTENT: f32 = 1.05;
const BINS: (usize, usize) = (20, 8);
/// How far below the water that it joins the ground of a rill, or that of a brook, may lie (m).
const MAX_CUT_M: (f32, f32) = (8.0, 40.0);
/// Cosine of the angle at which streams meet, ideally (~60 degrees) & at least (~45 degrees).
const MEETING: (f32, f32) = (0.5, 0.7);
/// Cosine of the smallest angle between two branches of a fork (60 degrees).
const FORK: f32 = 0.5;
/// How far apart streams stay from each other until they meet, in distances between springs.
const APART: f32 = 0.22;
/// Points of each curve.
pub(crate) const POINTS: usize = 4;

/// A place of the main rivers where a stream may end.
#[derive(Clone, Copy)]
pub(crate) struct Bank {
    pub pos: Vec3,
    pub downstream: Vec3,
    pub bed_m: f32,
    /// Only for streams from the left (1) or from the right (-1), or for all of them (0).
    pub side: f32,
    /// Size of the river there.
    pub size: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Point {
    pub pos: Vec3,
    pub size: f32,
    pub bed_m: f32,
    pub phase: f32,
    /// See `Station` in `rivers`.
    pub loose: f32,
    pub lift_m: f32,
}

/// Segments of a course, laid out so that the distance to all of them is worked out at once. The last ones may
/// repeat to fill `N`.
#[derive(Clone, Debug)]
pub(crate) struct Segments<const N: usize> {
    /// Start of each segment, the way to its end, and the square of its length.
    from: [[f64; N]; 3],
    way: [[f32; N]; 3],
    length_sq: [f32; N],
    /// Tells on which side of the segment a point lies.
    normal: [Vec3; N],
}

impl<const N: usize> Segments<N> {
    pub fn new(points: &[Vec3], least: f32) -> Self {
        let at = |k: usize| points[k.min(points.len() - 2)];
        let way = |k: usize| points[k.min(points.len() - 2) + 1] - at(k);
        let of = |v: Vec3, d: usize| [v.x, v.y, v.z][d];
        Self {
            from: std::array::from_fn(|d| std::array::from_fn(|k| f64::from(of(at(k), d)))),
            way: std::array::from_fn(|d| std::array::from_fn(|k| of(way(k), d))),
            length_sq: std::array::from_fn(|k| way(k).length_sq().max(least)),
            normal: std::array::from_fn(|k| at(k).cross(way(k))),
        }
    }

    /// Square of the distance to the closest segment, which one it is, where along it in `[0, 1]`, and the
    /// side the point lies on (1 or -1).
    #[inline]
    pub fn closest(&self, p: &[f64; 3]) -> (f32, usize, f32, f32) {
        let (mut rel, mut t, mut away) = ([[0.0f32; N]; 3], [0.0f32; N], [0.0f32; N]);
        for d in 0..3 {
            for k in 0..N {
                rel[d][k] = (p[d] - self.from[d][k]) as f32;
            }
        }
        for k in 0..N {
            let along = rel[0][k] * self.way[0][k] + rel[1][k] * self.way[1][k] + rel[2][k] * self.way[2][k];
            t[k] = (along / self.length_sq[k]).clamp(0.0, 1.0);
            let off = |d: usize| rel[d][k] - self.way[d][k] * t[k];
            let (x, y, z) = (off(0), off(1), off(2));
            away[k] = x * x + y * y + z * z;
        }
        let mut at = 0;
        for k in 1..N {
            if away[k] < away[at] {
                at = k;
            }
        }
        let side = if self.normal[at].dot(Vec3::new(rel[0][at], rel[1][at], rel[2][at])) < 0.0 { -1.0 } else { 1.0 };
        (away[at], at, t[at], side)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Stream {
    pub points: [Point; POINTS],
    /// Strahler order inside the cell.
    pub order: u8,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Tree {
    pub streams: Vec<Stream>,
    /// Segments of each of them
    lines: Vec<Segments<4>>,
    center: Vec3,
    east: Vec3,
    north: Vec3,
    inv_cell: f32,
    /// Squares of the index along a side
    bins: usize,
    /// Streams near square `b` are `near[offsets[b]..offsets[b + 1]]`.
    offsets: Vec<u32>,
    near: Vec<u16>,
    /// Places whose rain each stream gathers first, and the water each of them brings.
    pub springs: Vec<P2>,
    pub share: f32,
    /// Springs that may matter in square `b`, in order: `close[close_offsets[b]..close_offsets[b + 1]]`.
    close_offsets: Vec<u32>,
    close: Vec<u16>,
}

/// What a tree grows on.
pub(crate) struct Soil<'a> {
    pub cell: usize,
    pub center: Vec3,
    pub cell_rad: f32,
    /// Water to collect, in the unit of `RiverNetwork::discharge`.
    pub runoff: f32,
    pub banks: Vec<Bank>,
    /// Main rivers of this cell & of its neighbors, never crossed.
    pub barriers: Vec<(Vec3, Vec3)>,
    /// Altitude of the valley floors at a point, or `None` outside the cell & in the sea.
    pub floor_m: &'a dyn Fn(Vec3) -> Option<f32>,
    /// How deep water may cut through a rise of this altitude on its way (m).
    pub gorge_m: &'a dyn Fn(f32) -> f32,
    /// Altitude reached by a balanced bed: (from, distance in radians, size) -> altitude.
    pub climb_m: &'a dyn Fn(f32, f32, f32) -> f32,
    /// Phase of meanders over a distance (radians) for a size.
    pub turns: &'a dyn Fn(f32, f32) -> f32,
    /// Whether `floor_m` is the real ground, down which water runs, or only a rough mean.
    pub downhill: Option<f32>,
    /// How far streams are felt, in radians.
    pub reach: f32,
    /// Mean distance between springs, in cells.
    pub spacing: f32,
}

pub(crate) type P2 = (f32, f32);

struct Node {
    at: P2,
    /// Unit direction of the water that leaves.
    out: P2,
    key: f32,
    parent: Parent,
    floor_m: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Parent {
    None,
    Node(usize),
    Bank(usize),
}

struct Offer {
    key: f32,
    node: usize,
    to: Parent,
}
impl PartialEq for Offer {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Offer {}
impl PartialOrd for Offer {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Offer {
    fn cmp(&self, o: &Self) -> Ordering {
        o.key.total_cmp(&self.key).then(o.node.cmp(&self.node))
    }
}

fn hash01(a: u32, b: u32, c: u32) -> f32 {
    let mut v = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA6B) ^ c.wrapping_mul(0xC2B2_AE3D);
    v = (v ^ (v >> 15)).wrapping_mul(0x2C1B_3C6D);
    v = (v ^ (v >> 12)).wrapping_mul(0x297A_2D39);
    ((v ^ (v >> 15)) >> 8) as f32 / (1u32 << 24) as f32
}

fn cross(a: P2, b: P2, c: P2) -> f32 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

/// True if the inside of `a-b` crosses `c-d`.
fn crosses(a: P2, b: P2, c: P2, d: P2) -> bool {
    cross(a, b, c) * cross(a, b, d) < 0.0 && cross(c, d, a) * cross(c, d, b) < 0.0
}

/// Distance from `p` to the segment `a-b`.
fn away(p: P2, a: P2, b: P2) -> f32 {
    let (way, rel) = ((b.0 - a.0, b.1 - a.1), (p.0 - a.0, p.1 - a.1));
    let t = ((rel.0 * way.0 + rel.1 * way.1) / (way.0 * way.0 + way.1 * way.1).max(1e-12)).clamp(0.0, 1.0);
    (rel.0 - way.0 * t).hypot(rel.1 - way.1 * t)
}

/// 1 on the left of a stream that flows along `way` at `at`, -1 on its right. `tangent_basis` turns clockwise.
fn side_of(p: P2, at: P2, way: P2) -> f32 {
    if way.0 * (p.1 - at.1) - way.1 * (p.0 - at.0) < 0.0 { 1.0 } else { -1.0 }
}

/// Where a stream comes from when it meets another one that flows along `way`, from that side.
fn upstream(way: P2, side: f32) -> P2 {
    let len = way.0.hypot(way.1).max(1e-12);
    let (x, y, across) = (way.0 / len, way.1 / len, side * (1.0 - MEETING.0 * MEETING.0).sqrt());
    (y * across - x * MEETING.0, -x * across - y * MEETING.0)
}

fn between(a: P2, b: P2, t: f32) -> P2 {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Stream {
    /// The stream at `t` in `[0, 1]`, near where its bends cross its axis.
    pub fn crossing(&self, t: f32) -> (Point, Vec3) {
        use std::f32::consts::PI;
        let (k, f) = locate(t);
        let phase = mix(self.points[k].phase, self.points[k + 1].phase, f);
        let step = (self.points[k + 1].phase - self.points[k].phase) * (POINTS - 1) as f32;
        let shifted = t + ((phase / PI).round() * PI - phase) / step;
        let (k, f) = locate(if shifted.is_finite() && (shifted - t).abs() < 0.05 { shifted } else { t });
        let (a, b) = (&self.points[k], &self.points[k + 1]);
        let at = Point {
            pos: (a.pos + (b.pos - a.pos) * f).normalize(),
            size: mix(a.size, b.size, f),
            bed_m: mix(a.bed_m, b.bed_m, f),
            phase: mix(a.phase, b.phase, f),
            loose: mix(a.loose, b.loose, f),
            lift_m: 0.0,
        };
        (at, (b.pos - a.pos).normalize())
    }
}

fn locate(t: f32) -> (usize, f32) {
    let t = t.clamp(0.0, 1.0) * (POINTS - 1) as f32;
    let k = (t as usize).min(POINTS - 2);
    (k, t - k as f32)
}

/// Square of the index that holds a coordinate within `EXTENT`.
#[inline(always)]
fn bin(v: f32, bins: usize) -> usize {
    (((v + EXTENT) * (bins as f32 / (2.0 * EXTENT))) as usize).min(bins - 1)
}

impl Tree {
    /// Stands for a tree that the graphics card lacks.
    #[cfg(feature = "kernel")]
    pub const fn none() -> Self {
        let o = Vec3 { x: 0.0, y: 0.0, z: 0.0 };
        Self { streams: Vec::new(), lines: Vec::new(), center: o, east: o, north: o, inv_cell: 0.0, bins: 0, offsets: Vec::new(), near: Vec::new(), springs: Vec::new(), share: 0.0, close_offsets: Vec::new(), close: Vec::new() }
    }

    pub fn grow(soil: &Soil) -> Self {
        // Mean distance between springs, and longest link of the tree.
        let spacing = soil.spacing;
        let link = 1.9 * spacing;
        let (east, north) = soil.center.tangent_basis();
        let inv_cell = 1.0 / soil.cell_rad;
        let flat = |p: Vec3| ((p - soil.center).dot(east) * inv_cell, (p - soil.center).dot(north) * inv_cell);
        let lift = |(x, y): P2| (soil.center + east * (x * soil.cell_rad) + north * (y * soil.cell_rad)).normalize();
        let mut tree = Self { center: soil.center, east, north, inv_cell, bins: if soil.cell_rad < BROAD_RAD { BINS.1 } else { BINS.0 }, ..Self::default() };
        if soil.banks.is_empty() || soil.runoff <= 0.0 {
            return tree;
        }

        // Springs on an uneven triangular grid.
        let cell = soil.cell as u32;
        let rows = (EXTENT / (0.866 * spacing)) as i32;
        let mut nodes: Vec<Node> = Vec::new();
        let barriers: Vec<(P2, P2)> = soil.barriers.iter().map(|&(a, b)| (flat(a), flat(b))).collect();
        for j in -rows..=rows {
            for i in -(rows + 1)..=(rows + 1) {
                let key = ((j + 64) * 128 + i + 64) as u32;
                let shake = |k| (hash01(cell, key, k) - 0.5) * 0.85 * spacing;
                let shift = if j & 1 == 0 { 0.0 } else { 0.5 };
                let at = ((i as f32 + shift) * spacing + shake(1), j as f32 * 0.866 * spacing + shake(2));
                // Rain that falls beside a river needs no brook to reach it.
                if barriers.iter().any(|&(a, b)| away(at, a, b) < APART * spacing) {
                    continue;
                }
                if let Some(floor_m) = (soil.floor_m)(lift(at)) {
                    nodes.push(Node { at, out: (0.0, 0.0), key: f32::MAX, parent: Parent::None, floor_m });
                }
            }
        }
        let banks: Vec<(P2, P2)> = soil
            .banks
            .iter()
            .map(|b| {
                let d = (b.downstream.dot(east), b.downstream.dot(north));
                let len = d.0.hypot(d.1).max(1e-12);
                (flat(b.pos), (d.0 / len, d.1 / len))
            })
            .collect();

        // The tree grows from the banks. Links that would turn back on the flow cost more, and
        // chance decides between similar ones, which makes long winding branches.
        let price = |node: usize, from: P2, to: P2, out: P2, fall_m: f32| {
            let d = (to.0 - from.0, to.1 - from.1);
            let len = d.0.hypot(d.1);
            let along = (d.0 * out.0 + d.1 * out.1) / len.max(1e-9);
            let salt = (to.0.to_bits() >> 6) ^ to.1.to_bits().rotate_left(9);
            // Water prefers steep ways down, and hardly ever crosses a rise.
            let ease = soil.downhill.map_or(1.0, |radius_m| {
                let slope = fall_m / (len * soil.cell_rad * radius_m).max(1.0);
                if slope < 0.0 { 3.0 - 25.0 * slope } else { 1.0 / (0.25 + (slope / 0.15).min(1.5)) }
            });
            (len, ease * len * (0.45 + 1.1 * hash01(cell, node as u32, salt)) * (1.0 + 1.3 * (1.0 - along)))
        };
        let mut offers = BinaryHeap::new();
        for (n, node) in nodes.iter().enumerate() {
            for (b, &(at, out)) in banks.iter().enumerate() {
                if soil.banks[b].side * side_of(node.at, at, out) < 0.0 {
                    continue;
                }
                let (len, cost) = price(n, node.at, at, out, node.floor_m - soil.banks[b].bed_m);
                // Rather upstream or downstream than side by side with the river.
                let along = ((at.0 - node.at.0) * out.0 + (at.1 - node.at.1) * out.1) / len.max(1e-9);
                let cost = cost * (1.0 + 8.0 * (along - MEETING.1).max(0.0) / (1.0 - MEETING.1));
                if len < link {
                    offers.push(Offer { key: cost, node: n, to: Parent::Bank(b) });
                }
            }
        }
        let mut order: Vec<usize> = Vec::new();
        // Lowest altitude that water can have at each node.
        let mut level = vec![0.0f32; nodes.len()];
        let mut mouths: Vec<P2> = Vec::new();
        let mut links: Vec<(P2, P2)> = Vec::new();
        while let Some(Offer { key, node, to }) = offers.pop() {
            if nodes[node].parent != Parent::None {
                continue;
            }
            let from = nodes[node].at;
            let end = match to {
                Parent::Bank(b) => banks[b].0,
                Parent::Node(p) => nodes[p].at,
                Parent::None => continue,
            };
            // Water neither climbs onto a dam nor digs a deep trench to join a stream that lies higher.
            let below = match to {
                Parent::Bank(b) => soil.banks[b].bed_m,
                Parent::Node(p) => level[p],
                Parent::None => continue,
            };
            // Low country beside a river that runs higher up drains elsewhere: a brook from there would hold it up
            // to that river, as a tableland that ends in cliffs.
            let cut_m = if soil.downhill.is_some() { MAX_CUT_M.0 } else { MAX_CUT_M.1 };
            if nodes[node].floor_m < below - cut_m {
                continue;
            }
            // Streams do not all meet at the same place.
            let near = |m: &P2| (m.0 - end.0).hypot(m.1 - end.1) < 0.45 * spacing;
            if matches!(to, Parent::Bank(_)) && mouths.iter().any(near) {
                continue;
            }
            // Links stop just short of their end, which lies on a barrier when it is a bank.
            let tip = between(from, end, 0.98);
            if barriers.iter().chain(&links).any(|&(a, b)| crosses(from, tip, a, b)) {
                continue;
            }
            // Nor does a stream pass right beside another one without joining it.
            let beside = |&(a, b): &(P2, P2)| {
                b != end && a != end && (away(from, a, b) < APART * spacing || away(a, from, end) < APART * spacing || away(b, from, end) < APART * spacing)
            };
            if links.iter().any(beside) {
                continue;
            }
            // Two branches from nearly the same direction would run side by side.
            let twin = |&(a, b): &(P2, P2)| {
                let (u, v) = ((from.0 - end.0, from.1 - end.1), (a.0 - end.0, a.1 - end.1));
                b == end && u.0 * v.0 + u.1 * v.1 > FORK * u.0.hypot(u.1) * v.0.hypot(v.1)
            };
            if matches!(to, Parent::Node(_)) && links.iter().any(twin) {
                continue;
            }
            links.push((from, end));
            level[node] = (nodes[node].floor_m - (soil.gorge_m)(nodes[node].floor_m)).max(below);
            if matches!(to, Parent::Bank(_)) {
                mouths.push(end);
            }
            let len = (end.0 - from.0).hypot(end.1 - from.1).max(1e-9);
            let out = ((end.0 - from.0) / len, (end.1 - from.1) / len);
            let n = &mut nodes[node];
            (n.parent, n.key, n.out) = (to, key, out);
            order.push(node);
            let here_m = nodes[node].floor_m;
            for other in 0..nodes.len() {
                if nodes[other].parent == Parent::None {
                    let (len, cost) = price(other, nodes[other].at, from, out, nodes[other].floor_m - here_m);
                    if len < link {
                        offers.push(Offer { key: 0.6 * key + cost, node: other, to: Parent::Node(node) });
                    }
                }
            }
        }
        if order.is_empty() {
            return tree;
        }

        // Flows & Strahler orders, from the springs down.
        let share = soil.runoff / order.len() as f32;
        tree.share = share;
        tree.springs = order.iter().map(|&n| nodes[n].at).collect();
        let mut flow = vec![share; nodes.len()];
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
        let mut strahler = vec![1u8; nodes.len()];
        for &n in order.iter().rev() {
            let top = children[n].iter().map(|&c| strahler[c]).max().unwrap_or(0);
            let twins = children[n].iter().filter(|&&c| strahler[c] == top).count();
            strahler[n] = if twins > 1 { top + 1 } else { top.max(1) };
            if let Parent::Node(p) = nodes[n].parent {
                flow[p] += flow[n];
                children[p].push(n);
            }
        }

        // Water that meets a rise cuts through it: no bed lies above the ground further upstream.
        let mut floor: Vec<f32> = nodes.iter().map(|n| n.floor_m).collect();
        for &n in order.iter().rev() {
            if let Parent::Node(p) = nodes[n].parent {
                floor[p] = floor[p].min(floor[n]);
            }
        }

        // Beds & meanders, from the banks up.
        let mut bed = vec![0.0f32; nodes.len()];
        let mut phase = vec![0.0f32; nodes.len()];
        for &n in &order {
            let (below, start, end) = match nodes[n].parent {
                Parent::Node(p) => (bed[p], phase[p], nodes[p].at),
                Parent::Bank(b) => (soil.banks[b].bed_m, 0.0, banks[b].0),
                Parent::None => continue,
            };
            let run = (end.0 - nodes[n].at.0).hypot(end.1 - nodes[n].at.1) * soil.cell_rad;
            let size = flow[n].sqrt();
            bed[n] = floor[n].min((soil.climb_m)(below, run, size)).max(below + 0.3);
            phase[n] = start + (soil.turns)(run, size);
        }

        // Between two nodes the bed follows the ground too, as far as water still runs down.
        let ground_at = |at: P2, below: f32, above: f32, straight: f32| match soil.downhill {
            Some(_) => (soil.floor_m)(lift(at)).unwrap_or(straight).clamp(below, above.max(below)),
            None => straight,
        };
        let half: Vec<f32> = (0..nodes.len())
            .map(|n| match nodes[n].parent {
                Parent::Node(p) => ground_at(between(nodes[n].at, nodes[p].at, 0.5), bed[p], bed[n], 0.5 * (bed[n] + bed[p])),
                _ => bed[n],
            })
            .collect();

        // Whether each stream ends in another one, instead of going on.
        let mut ends_here: Vec<bool> = Vec::new();
        // Curves: each goes from halfway to its spring side to halfway to the next node.
        for &n in &order {
            let here = &nodes[n];
            let size = flow[n].sqrt();
            let (end, end_bed, end_phase) = match here.parent {
                Parent::Node(p) => (between(here.at, nodes[p].at, 0.5), half[n], 0.5 * (phase[n] + phase[p])),
                Parent::Bank(b) => (banks[b].0, soil.banks[b].bed_m, 0.0),
                Parent::None => continue,
            };
            let curve = |a: P2, a_size: f32, a_bed: f32, a_phase: f32, via: P2, end: P2, end_size: f32, knee: [f32; 2], end_bed: f32, end_phase: f32| -> [Point; POINTS] {
                let mut above = a_bed;
                std::array::from_fn(|k| {
                    let t = k as f32 / (POINTS - 1) as f32;
                    let at = between(between(a, via, t), between(via, end, t), t);
                    let halfway = |from: f32, mid: f32, to: f32| if t < 0.5 { mix(from, mid, 2.0 * t) } else { mix(mid, to, 2.0 * t - 1.0) };
                    let straight = halfway(a_bed, knee[0], end_bed);
                    if k > 0 && k < POINTS - 1 {
                        above = ground_at(at, end_bed, above, straight);
                    }
                    Point {
                        pos: lift(at),
                        size: mix(a_size, end_size, t),
                        bed_m: if k > 0 && k < POINTS - 1 { above } else { straight },
                        phase: halfway(a_phase, knee[1], end_phase),
                        loose: 1.0,
                        lift_m: 0.0,
                    }
                })
            };
            // The last stream before a confluence: it leaves `a` towards `heading`, turns, and goes straight to `to`
            // from `up`. It no longer winds there, or its bends would cut those of the other one.
            let mouth = |a: P2, a_size: f32, [a_bed, knee_bed]: [f32; 2], a_phase: f32, heading: P2, to: P2, up: P2, to_size: f32, end_size: f32, end_bed: f32| -> [Point; POINTS] {
                let len = (to.0 - a.0).hypot(to.1 - a.1);
                let calm = (calm_rad(to_size, end_size) * inv_cell).clamp(0.08 * len, 0.35 * len);
                let gate = (to.0 + up.0 * calm, to.1 + up.1 * calm);
                let (far, ahead) = ((gate.0 - a.0).hypot(gate.1 - a.1), heading.0.hypot(heading.1).max(1e-12));
                let bend = |x: f32, h: f32, u: f32, g: f32| 0.125 * (x + 3.0 * (x + 0.3 * far * h / ahead) + 3.0 * (g + 0.3 * far * u) + g);
                let line = [a, (bend(a.0, heading.0, up.0, gate.0), bend(a.1, heading.1, up.1, gate.1)), gate, to];
                let (mut above, mut phase) = (a_bed, a_phase);
                std::array::from_fn(|k| {
                    let t = [0.0, 0.45, 0.88, 1.0][k];
                    let straight = if t < 0.5 { mix(a_bed, knee_bed, 2.0 * t) } else { mix(knee_bed, end_bed, 2.0 * t - 1.0) };
                    if k > 0 {
                        above = if k < POINTS - 1 { ground_at(line[k], end_bed, above, straight) } else { end_bed };
                        phase -= (soil.turns)((line[k].0 - line[k - 1].0).hypot(line[k].1 - line[k - 1].1) * soil.cell_rad, end_size);
                    }
                    Point { pos: lift(line[k]), size: mix(a_size, end_size, t), bed_m: above, phase, loose: if k == POINTS - 1 { 0.0 } else { 1.0 }, lift_m: 0.0 }
                })
            };
            let knee = [bed[n], phase[n]];
            let main = children[n].iter().copied().max_by(|&a, &b| flow[a].total_cmp(&flow[b]));
            let bank = |a: P2| match here.parent {
                Parent::Bank(b) => Some((upstream(banks[b].1, if soil.banks[b].side != 0.0 { soil.banks[b].side } else { side_of(a, end, banks[b].1) }), soil.banks[b].size)),
                _ => None,
            };
            let stem = match (main, bank(here.at)) {
                (Some(c), Some((up, to_size))) => {
                    let a = between(nodes[c].at, here.at, 0.5);
                    mouth(a, flow[c].sqrt(), [half[c], bed[n]], 0.5 * (phase[c] + phase[n]), (here.at.0 - a.0, here.at.1 - a.1), end, up, to_size, size, end_bed)
                }
                (None, Some((up, to_size))) => mouth(here.at, 0.05 * size, [bed[n], 0.5 * (bed[n] + end_bed)], phase[n], (end.0 - here.at.0, end.1 - here.at.1), end, up, to_size, size, end_bed),
                (Some(c), None) => curve(
                    between(nodes[c].at, here.at, 0.5), flow[c].sqrt(), half[c], 0.5 * (phase[c] + phase[n]),
                    here.at, end, size, knee, end_bed, end_phase,
                ),
                // Springs start from nothing.
                (None, None) => curve(here.at, 0.05 * size, bed[n], phase[n], between(here.at, end, 0.5), end, size, [0.5 * (bed[n] + end_bed), 0.5 * (phase[n] + end_phase)], end_bed, end_phase),
            };
            tree.streams.push(Stream { points: stem, order: strahler[n] });
            ends_here.push(matches!(here.parent, Parent::Bank(_)));
            // The others flow into the stem on their way, where they meet it at a good angle.
            let axis = stem.map(|p| flat(p.pos));
            for &c in children[n].iter().filter(|&&c| Some(c) != main) {
                let own = flow[c].sqrt();
                let (a, a_bed, a_phase) = (between(nodes[c].at, here.at, 0.5), half[c], 0.5 * (phase[c] + phase[n]));
                let toward = (here.at.0 - a.0, here.at.1 - a.1);
                let meet = |t: f32| {
                    let (k, f) = locate(t);
                    let way = (axis[k + 1].0 - axis[k].0, axis[k + 1].1 - axis[k].1);
                    let side = side_of(a, between(axis[k], axis[k + 1], f), way);
                    // Between two bends of the stem that leave it the way (see `Reach::crossing_from`).
                    let f = {
                        use std::f32::consts::PI;
                        let (from, to) = (stem[k].phase, stem[k + 1].phase);
                        let first = if side > 0.0 { PI } else { 0.0 };
                        let turn = ((mix(from, to, f) - first) / (2.0 * PI)).round() * 2.0 * PI + first;
                        let g = (turn - from) / (to - from);
                        if g.is_finite() && (0.0..=1.0).contains(&g) { g } else { f }
                    };
                    let to = between(axis[k], axis[k + 1], f);
                    let bed_m = mix(stem[k].bed_m, stem[k + 1].bed_m, f);
                    let last = (to.0 - a.0, to.1 - a.1);
                    let along = (last.0 * way.0 + last.1 * way.1) / (last.0.hypot(last.1) * way.0.hypot(way.1)).max(1e-12);
                    (to, bed_m, upstream(way, side), (along - MEETING.0).abs(), mix(stem[k].size, stem[k + 1].size, f))
                };
                let (to, to_bed, up, _, to_size) = (2..=18)
                    .map(|k| meet(k as f32 / 20.0))
                    .filter(|m| m.1 <= a_bed - 0.2)
                    .min_by(|a, b| a.3.total_cmp(&b.3))
                    .unwrap_or_else(|| meet((POINTS - 2) as f32 / (POINTS - 1) as f32));
                let side = mouth(a, own, [a_bed, 0.5 * (a_bed + to_bed)], a_phase, toward, to, up, to_size, own, to_bed);
                tree.streams.push(Stream { points: side, order: strahler[c] });
                ends_here.push(true);
            }
        }
        for k in (0..tree.streams.len()).filter(|&k| ends_here[k]) {
            tree.stop_at_first_crossing(k);
        }
        tree.index(1.05 * soil.reach * inv_cell);
        tree
    }

    /// Curves may cut each other where straight links did not: stream `k` then flows into the first one it
    /// meets, unless that one lies higher.
    fn stop_at_first_crossing(&mut self, k: usize) {
        let own = self.streams[k].points;
        let axis = own.map(|p| self.flat(p.pos));
        let last = (POINTS - 1) as f32;
        // Where along it, and the bed of the other one there
        let mut first: Option<(f32, f32)> = None;
        for (_, other) in self.streams.iter().enumerate().filter(|&(o, _)| o != k) {
            let line = other.points.map(|p| self.flat(p.pos));
            for i in 0..POINTS - 1 {
                for j in 0..POINTS - 1 {
                    let (a, b, c, d) = (axis[i], axis[i + 1], line[j], line[j + 1]);
                    if !crosses(a, b, c, d) {
                        continue;
                    }
                    let (u, v) = (cross(c, d, a), cross(c, d, b));
                    let (x, y) = (cross(a, b, c), cross(a, b, d));
                    let t = (i as f32 + u / (u - v)) / last;
                    let bed_m = mix(other.points[j].bed_m, other.points[j + 1].bed_m, x / (x - y));
                    if t > 0.1 && t < 0.98 && bed_m < own[0].bed_m && first.is_none_or(|f| t < f.0) {
                        first = Some((t, bed_m));
                    }
                }
            }
        }
        let Some((end, end_m)) = first else { return };
        // What it would leave dry must feed nobody, or others would end nowhere.
        let fed = self.streams.iter().enumerate().filter(|&(o, _)| o != k).any(|(_, other)| {
            let mouth = self.flat(other.points[POINTS - 1].pos);
            (0..POINTS - 1).any(|i| {
                let from = (i as f32 / last).max(end);
                let to = (i + 1) as f32 / last;
                let at = |t: f32| between(axis[i], axis[i + 1], t * last - i as f32);
                from < to && away(mouth, at(from), at(to)) < 1e-4
            })
        });
        if fed {
            return;
        }
        let mut above = own[0].bed_m;
        self.streams[k].points = std::array::from_fn(|n| {
            let (i, f) = locate(end * n as f32 / last);
            let (a, b) = (&own[i], &own[i + 1]);
            above = if n == POINTS - 1 { end_m } else { mix(a.bed_m, b.bed_m, f).clamp(end_m, above) };
            Point { pos: (a.pos + (b.pos - a.pos) * f).normalize(), size: mix(a.size, b.size, f), bed_m: above, phase: mix(a.phase, b.phase, f), loose: if n == POINTS - 1 { 0.0 } else { 1.0 }, lift_m: 0.0 }
        });
    }

    pub fn lift(&self, (x, y): P2) -> Vec3 {
        let cell_rad = 1.0 / self.inv_cell;
        (self.center + self.east * (x * cell_rad) + self.north * (y * cell_rad)).normalize()
    }

    pub fn flat(&self, p: Vec3) -> P2 {
        let d = p - self.center;
        (d.dot(self.east) * self.inv_cell, d.dot(self.north) * self.inv_cell)
    }

    /// Lists the streams within `reach` (in cells) of each square.
    fn index(&mut self, reach: f32) {
        self.lines = self.streams.iter().map(|s| Segments::new(&s.points.map(|p| p.pos), 1e-24)).collect();
        let n = self.bins;
        let side = 2.0 * EXTENT / n as f32;
        let mut bins: Vec<Vec<u16>> = vec![Vec::new(); n * n];
        for (k, s) in self.streams.iter().enumerate() {
            let pts = s.points.map(|p| self.flat(p.pos));
            let bin = |v: f32| (((v + EXTENT) / side).floor() as i32).clamp(0, n as i32 - 1);
            let range = |f: fn(&P2) -> f32| {
                let lo = pts.iter().map(f).fold(f32::MAX, f32::min) - reach;
                let hi = pts.iter().map(f).fold(f32::MIN, f32::max) + reach;
                bin(lo)..=bin(hi)
            };
            for y in range(|p| p.1) {
                for x in range(|p| p.0) {
                    bins[y as usize * n + x as usize].push(k as u16);
                }
            }
        }
        self.offsets.push(0);
        for b in bins {
            self.near.extend(b);
            self.offsets.push(self.near.len() as u32);
        }
    }

    /// Lists, for each square, the springs that `owner` & `springs_near` could find from it, up to
    /// `reach` (in radians).
    pub fn index_springs(&mut self, reach: f32) {
        let bins = self.bins;
        let side = 2.0 * EXTENT / bins as f32;
        // A spring is found from `p` only if it is at most twice `reach` further than the closest
        // one, and both distances change by half a diagonal at most within the square.
        let slack = 1.01 * (side * std::f32::consts::SQRT_2 + 2.0 * reach * self.inv_cell);
        self.close_offsets.push(0);
        for b in 0..bins * bins {
            let mid = |k: usize| (k as f32 + 0.5) * side - EXTENT;
            let (x, y) = (mid(b % bins), mid(b / bins));
            let away = |s: &P2| (s.0 - x).hypot(s.1 - y);
            let nearest = self.springs.iter().map(away).fold(f32::MAX, f32::min);
            self.close.extend((0..self.springs.len()).filter(|&k| away(&self.springs[k]) <= nearest + slack).map(|k| k as u16));
            self.close_offsets.push(self.close.len() as u32);
        }
    }

    /// Calls `f` on the springs worth looking at from a point, in order.
    #[inline]
    fn each_close(&self, (x, y): P2, mut f: impl FnMut(usize)) {
        if self.close_offsets.is_empty() || x.abs() >= EXTENT || y.abs() >= EXTENT {
            return (0..self.springs.len()).for_each(f);
        }
        let b = bin(y, self.bins) * self.bins + bin(x, self.bins);
        for &k in &self.close[self.close_offsets[b] as usize..self.close_offsets[b + 1] as usize] {
            f(k as usize);
        }
    }

    /// Closest spring to `p`.
    pub fn owner(&self, p: Vec3) -> Option<usize> {
        let (x, y) = self.flat(p);
        let mut best = None;
        let mut least = f32::INFINITY;
        self.each_close((x, y), |k| {
            let s = self.springs[k];
            let away = (s.0 - x).powi(2) + (s.1 - y).powi(2);
            if away < least {
                (best, least) = (Some(k), away);
            }
        });
        best
    }

    /// Calls `f` on every spring whose own ground lies within `reach` (radians) of `p`.
    pub fn springs_near(&self, p: Vec3, reach: f32, mut f: impl FnMut(usize)) {
        let Some(own) = self.owner(p) else { return };
        let (x, y) = self.flat(p);
        let away = |s: P2| (s.0 - x).powi(2) + (s.1 - y).powi(2);
        let (o, reach) = (self.springs[own], reach * self.inv_cell);
        let own_away = away(o);
        self.each_close((x, y), |k| {
            // Distance to the line halfway between both springs.
            let s = self.springs[k];
            let apart = ((s.0 - o.0).powi(2) + (s.1 - o.1).powi(2)).sqrt();
            if k == own || away(s) - own_away < 2.0 * reach * apart {
                f(k);
            }
        });
    }

    /// Streams that may flow near `p`.
    #[inline]
    pub fn around(&self, p: Vec3) -> impl Iterator<Item = &Stream> {
        self.lines_around(p).map(|(stream, _)| stream)
    }

    /// The same, with their segments.
    #[inline]
    pub fn lines_around(&self, p: Vec3) -> impl Iterator<Item = (&Stream, &Segments<4>)> {
        let (x, y) = self.flat(p);
        let inside = !self.offsets.is_empty() && x.abs() < EXTENT && y.abs() < EXTENT;
        let range = if inside {
            let b = bin(y, self.bins) * self.bins + bin(x, self.bins);
            self.offsets[b] as usize..self.offsets[b + 1] as usize
        } else {
            0..0
        };
        self.near[range].iter().map(|&k| (&self.streams[k as usize], &self.lines[k as usize]))
    }
}
