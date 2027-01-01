//! Fine relief carved by simulated erosion, one quadtree level at a time.
//!
//! The mesh of the simulation stops at ~10 km, or ~60 km for quick drafts. Below, every tile inherits the ground of its parent,
//! gets some fresh roughness and goes through a few steps of erosion: water runs down to the
//! steepest neighbors and gathers, rivers cut their bed in proportion to its flow, slopes too
//! steep to hold crumble. Branching valleys, spurs and sharp divides emerge by themselves.
//!
//! One step only looks `REACH` pixels around, so a wide enough margin makes neighboring tiles agree
//! exactly on their common border, whatever the order in which they are computed.

use crate::light;
use crate::volcanoes::Volcanoes;
use crate::lod::{cube_to_sphere_f64, TILE_TEX_RES};
use rayon::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use world_core::math::{smoothstep, Vec3};
use world_core::rock::RockTables;
use world_core::Suite;
use world_sim::rivers::{Rills, Walls};
use world_sim::WorldSnapshot;

/// First level with erosion (~5 km per pixel), and last one (~2.4 m).
pub const FIRST_LEVEL: u8 = 3;
pub const LAST_LEVEL: u8 = 14;
/// Level at which `geology::crests` rise (~1.2 km per pixel): on wider pixels erosion would wear them all.
pub const CREST_LEVEL: u8 = 5;
/// How far up they stand between the slopes that rise from the rivers around, from the gentlest to the steepest.
const CREST_SHARE: f32 = 0.45;
const REACH: usize = 2;
const FIRST_STEPS: usize = 34;
const STEPS: usize = 7;
/// Passes of rockfall alone after them, so that walls crumble down to their foot.
const SLUMPS: usize = 8;
/// Valid pixels kept around a tile: what the margin of its children needs.
const MARGIN: usize = REACH * STEPS + SLUMPS + LOOKS + 2 * FACE_REACH;
const SIDE: usize = TILE_TEX_RES + 2 * MARGIN;
/// Intervals between pixels along a tile; borders are shared.
const SPAN: i32 = TILE_TEX_RES as i32 - 1;

/// River incision per step for the flow of a single pixel.
const INCISION: f32 = 0.055;
/// Steepest slope (rise over run) that holds in an average rock, whose `talus` is `MEAN_TALUS`.
/// Mountainsides fail beyond ~30 degrees, up to 37 in the hardest rocks.
const TALUS: f32 = 0.50;
const MEAN_TALUS: f32 = 1.30;
/// Walls stand steeper than the mountainsides they belong to: added by the finest levels.
const FINE_TALUS: f32 = 0.30;
/// Slope of fallen rocks.
const SCREE: f32 = 0.60;
/// Share of what is too steep that falls at each step; above ~0.12 the ground would ripple.
const ROCKFALL: f32 = 0.11;
/// Steps of erosion between two looks at which rock is bare, and how far all these looks reach.
const ROCK_STEPS: usize = 3;
const LOOKS: usize = STEPS.div_ceil(ROCK_STEPS);
/// First level whose mountainsides break along fractures, width of the faces between these & how far around a
/// pixel they are read, in pixels of the parent.
const FACES_FROM: u8 = 5;
const FACE: i32 = 9;
const FACE_REACH: usize = 15;
/// Size of the zones where rock is more or less broken (m).
const JOINTS_M: f32 = 1300.0;
/// Smoothing of the ground by soil creep, and by the wandering of large rivers.
const CREEP: f32 = 0.012;
const WANDER: f32 = 0.10;
/// Smoothing of the debris & snow of high mountains.
const DRIFT: f32 = 0.10;
/// Height of the roughness added at each level, relative to its wavelength.
const ROUGHNESS: f32 = 0.10;

/// Lowest altitude rivers can reach, as a share of the regional one.
const FLOOR: f32 = 0.20;
/// Height of the random bumps of single pixels, relative to their width.
const GRAIN: f32 = 0.30;

/// Mean twist of the inherited ground, in pixels of the parent (1.2 at most).
const WARP: f32 = 2.2;

const MAX_FIELDS: usize = 420;
/// Half-width of the strip where two faces of the cube blend (their pixel grids differ).
const SEAM: f64 = 0.004;

/// Ground before erosion at one pixel.
#[derive(Clone, Copy, Default)]
pub struct Ground {
    /// Altitude without mountains (m).
    pub base_m: f32,
    /// Relief raised by tectonics (m) at the first level, height of crests at `CREST_LEVEL`, otherwise not used.
    pub uplift_m: f32,
    /// How rugged the region is, in `[0, 1]`.
    pub rugged: f32,
    /// Altitudes allowed by the valleys of the river network (m).
    pub walls: Walls,
    /// 0 where erosion must not act: sea, lakes.
    pub active: f32,
    /// Random roughness of the level, in about `[-1, 1]`.
    pub noise: f32,
    /// Shift of the ground inherited from the parent, in about `[-1, 1]`.
    pub warp: [f32; 2],
    /// Pile of rocks under the ground, and the altitude of its reference level (m).
    pub suite: Suite,
    pub top_m: f32,
}

impl Ground {
    /// Altitude `h` kept within the slopes that rise from the rivers around.
    #[inline(always)]
    fn in_valleys(&self, h: f32) -> f32 {
        h + (self.walls.hold(h) - h) * self.active
    }
}

/// Squares of ground no longer needed: they weigh up to 10 MB, which the system would otherwise hand out
/// page by page, and clear, for every tile.
static GROUNDS: Mutex<Vec<Vec<Ground>>> = Mutex::new(Vec::new());
const MAX_GROUNDS: usize = 12;

pub fn blank_ground(len: usize) -> Vec<Ground> {
    let mut all = GROUNDS.lock().unwrap();
    // The smallest one that is large enough
    let fit = (0..all.len()).filter(|&i| all[i].capacity() >= len).min_by_key(|&i| all[i].capacity());
    let mut ground = fit.map_or_else(Vec::new, |i| all.swap_remove(i));
    drop(all);
    ground.clear();
    ground.resize(len, Ground::default());
    ground
}

pub fn recycle_ground(ground: Vec<Ground>) {
    let mut all = GROUNDS.lock().unwrap();
    if all.len() < MAX_GROUNDS {
        all.push(ground);
    }
}

#[path = "terrain_card.rs"]
pub(crate) mod card;

/// Eroded relief of one tile.
pub(crate) struct Field {
    /// Height above `Ground::base_m` (m).
    relief: Vec<f32>,
    /// Water flow, in pixels of catchment.
    flow: Vec<f32>,
    /// `Ground::base_m`
    base: Vec<f32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub(crate) face: u8,
    pub(crate) level: u8,
    pub(crate) x: i32,
    pub(crate) y: i32,
}

#[derive(Default)]
struct Cache {
    tick: u64,
    fields: HashMap<Key, (u64, Arc<Field>)>,
}

/// Eroded terrain of one world, computed on demand.
pub struct Terrain {
    pub volcanoes: Arc<Volcanoes>,
    cache: Mutex<Cache>,
    /// Rills by cell & spring, and what tells the ones of this world apart in `NEAR_RILLS`.
    rills: Mutex<HashMap<(u32, u16), Arc<Rills>>>,
    id: u64,
    /// On the graphics card: the rills that a job needs.
    pub table: RillTable,
    /// Relief already known elsewhere, asked for before it is worked out.
    pub(crate) lender: std::sync::OnceLock<Lender>,
}
pub(crate) type Lender = Box<dyn Fn(Key) -> Option<Field> + Send + Sync>;

/// Rills sorted by cell & spring.
#[repr(C)]
pub struct RillTable {
    pub list: *const (u64, *const Rills),
    pub len: usize,
}
unsafe impl Send for RillTable {}
unsafe impl Sync for RillTable {}
impl RillTable {
    pub const EMPTY: Self = Self { list: std::ptr::null(), len: 0 };
    pub fn key(cell: u32, spring: u16) -> u64 {
        u64::from(cell) << 16 | u64::from(spring)
    }
    #[cfg(feature = "kernel")]
    fn find(&self, key: u64) -> Option<&Rills> {
        let (mut lo, mut hi) = (0usize, self.len);
        while lo < hi {
            let mid = (lo + hi) / 2;
            // SAFETY: `list` holds `len` entries.
            let e = unsafe { &*self.list.add(mid) };
            if e.0 == key {
                return Some(unsafe { &*e.1 });
            }
            if e.0 < key { lo = mid + 1 } else { hi = mid }
        }
        None
    }
}

static WORLDS: AtomicU64 = AtomicU64::new(1);
const MAX_RILLS: usize = 4000;

thread_local! {
    /// Last rills used by this thread, which nearly always asks for the same ones.
    static NEAR_RILLS: RefCell<Vec<(u64, u32, u16, Arc<Rills>)>> = const { RefCell::new(Vec::new()) };
}

/// Evaluates the ground of a square of `side` pixels whose first one is `(x0, y0)`, in pixels of
/// the whole face at `level`.
pub type GroundFn<'a> = &'a (dyn Fn(u8, u8, i32, i32, usize) -> Vec<Ground> + Sync);

/// Relief & log2 of the flow at one point.
#[derive(Clone, Copy, Default)]
pub struct Eroded {
    pub relief_m: f32,
    pub log_flow: f32,
}

/// Position of `dir` on the plane of `face`, if it faces it.
fn on_face(face: u8, d: [f64; 3]) -> Option<(f64, f64)> {
    let [x, y, z] = d;
    let (axis, u, v) = match face {
        0 => (x, -z, y),
        1 => (-x, z, y),
        2 => (y, x, -z),
        3 => (-y, x, z),
        4 => (z, x, y),
        _ => (-z, -x, y),
    };
    (axis > 0.2).then(|| (u / axis, v / axis))
}

/// Face of the cube seen from the center towards `dir`, and the position on it.
pub fn face_of(dir: Vec3) -> (u8, f64, f64) {
    face_of_fine([f64::from(dir.x), f64::from(dir.y), f64::from(dir.z)])
}

pub fn face_of_fine(d: [f64; 3]) -> (u8, f64, f64) {
    let inside = |&(_, u, v): &(u8, f64, f64)| u.abs().max(v.abs()) <= 1.0 + 1e-6;
    (0..6u8).filter_map(|f| on_face(f, d).map(|(u, v)| (f, u, v))).find(inside).unwrap()
}

fn cube_point(face: u8, u: f64, v: f64) -> [f64; 3] {
    match face {
        0 => [1.0, v, -u],
        1 => [-1.0, v, u],
        2 => [u, 1.0, -v],
        3 => [u, -1.0, v],
        4 => [u, v, 1.0],
        _ => [-u, v, -1.0],
    }
}

impl Terrain {
    pub fn new(world: &WorldSnapshot) -> Self {
        Self { volcanoes: Arc::new(Volcanoes::build(world)), cache: Mutex::default(), rills: Mutex::default(), id: WORLDS.fetch_add(1, Ordering::Relaxed), table: RillTable::EMPTY, lender: std::sync::OnceLock::new() }
    }

    pub fn bare(&self) -> Self {
        self.bare_with(Arc::clone(&self.volcanoes))
    }
    /// The same for the card, where `volcanoes` are elsewhere.
    pub(crate) fn bare_with(&self, volcanoes: Arc<Volcanoes>) -> Self {
        Self { volcanoes, cache: Mutex::default(), rills: Mutex::default(), id: self.id, table: RillTable::EMPTY, lender: std::sync::OnceLock::new() }
    }
    /// The same relief for the same world with later changes made by hand, which it does not depend on until rivers
    /// follow them.
    pub fn again(&self) -> Self {
        let (cache, rills) = (self.cache.lock().unwrap(), self.rills.lock().unwrap());
        Self { cache: Mutex::new(Cache { tick: cache.tick, fields: cache.fields.clone() }), rills: Mutex::new(rills.clone()), ..self.bare() }
    }
    pub(crate) fn known_rills(&self, key: (u32, u16)) -> Option<Arc<Rills>> {
        self.rills.lock().unwrap().get(&key).cloned()
    }

    pub fn knows_rills(&self, key: (u32, u16)) -> bool {
        self.rills.lock().unwrap().contains_key(&key)
    }

    /// Rills around a spring, grown by `grow` on first use. No lock is held meanwhile: growing them
    /// needs the ground of coarser levels.
    pub fn rills(&self, cell: u32, spring: u16, grow: impl FnOnce() -> Rills) -> Arc<Rills> {
        let near = NEAR_RILLS.with_borrow(|near| {
            near.iter().find(|n| (n.0, n.1, n.2) == (self.id, cell, spring)).map(|n| Arc::clone(&n.3))
        });
        if let Some(rills) = near {
            return rills;
        }
        let known = self.rills.lock().unwrap().get(&(cell, spring)).cloned();
        let rills = known.unwrap_or_else(|| {
            let grown = Arc::new(grow());
            let mut all = self.rills.lock().unwrap();
            if all.len() >= MAX_RILLS {
                all.clear();
            }
            Arc::clone(all.entry((cell, spring)).or_insert(grown))
        });
        NEAR_RILLS.with_borrow_mut(|near| {
            if near.len() >= 24 {
                near.remove(0);
            }
            near.push((self.id, cell, spring, Arc::clone(&rills)));
        });
        rills
    }

    #[cfg(feature = "kernel")]
    #[inline]
    pub fn with_rills(&self, cell: u32, spring: u16, _: impl FnOnce() -> Rills, f: &mut dyn FnMut(&Rills)) {
        match self.table.find(RillTable::key(cell, spring)) {
            Some(rills) => f(rills),
            None => world_core::missing(RillTable::key(cell, spring)),
        }
    }

    #[cfg(not(feature = "kernel"))]
    /// As `rills`, lending them to `f`, which must not ask for others.
    pub fn with_rills(&self, cell: u32, spring: u16, grow: impl FnOnce() -> Rills, f: &mut dyn FnMut(&Rills)) {
        let known = NEAR_RILLS.with_borrow(|near| match near.iter().find(|n| (n.0, n.1, n.2) == (self.id, cell, spring)) {
            Some(n) => {
                f(&n.3);
                true
            }
            None => false,
        });
        if !known {
            f(&self.rills(cell, spring, grow));
        }
    }

    /// Whether the relief a tile inherits is there already.
    pub fn has_parent(&self, level: u8, face: u8, x: u32, y: u32) -> bool {
        let up = level.min(LAST_LEVEL + 1).saturating_sub(1);
        let shift = level - up.min(level);
        up < FIRST_LEVEL || self.cache.lock().unwrap().fields.contains_key(&Key { face, level: up, x: (x >> shift) as i32, y: (y >> shift) as i32 })
    }

    fn field(&self, key: Key, radius_m: f32, ground: GroundFn) -> Arc<Field> {
        {
            let mut cache = self.cache.lock().unwrap();
            cache.tick += 1;
            let tick = cache.tick;
            if let Some((used, field)) = cache.fields.get_mut(&key) {
                *used = tick;
                return Arc::clone(field);
            }
        }
        let lent = self.lender.get().and_then(|ask| ask(key));
        let parent = (lent.is_none() && key.level > FIRST_LEVEL).then(|| {
            let up = Key { face: key.face, level: key.level - 1, x: key.x >> 1, y: key.y >> 1 };
            (up, self.field(up, radius_m, ground))
        });
        let field = Arc::new(lent.unwrap_or_else(|| erode(key, parent.as_ref().map(|(k, f)| (*k, &**f)), radius_m, ground)));
        let mut cache = self.cache.lock().unwrap();
        if cache.fields.len() >= MAX_FIELDS {
            let mut ages: Vec<(u64, Key)> = cache.fields.iter().map(|(k, (t, _))| (*t, *k)).collect();
            ages.sort_unstable_by_key(|&(t, _)| t);
            for (_, k) in ages.iter().take(MAX_FIELDS / 8) {
                cache.fields.remove(k);
            }
        }
        let tick = cache.tick;
        cache.fields.insert(key, (tick, Arc::clone(&field)));
        field
    }

    /// Relief that casts shadows on a tile, see `light`.
    pub(crate) fn heights(&self, face: u8, level: u8, tx: u32, ty: u32, radius_m: f32, ground: GroundFn) -> Vec<(Key, Arc<Field>)> {
        light::wanted(face, level, tx, ty, radius_m).map(|k| (k, self.field(k, radius_m, ground))).collect()
    }

    /// Eroded relief of the `side` x `side` pixels starting at `(x0, y0)` on the face, at `level`.
    /// Zero before `FIRST_LEVEL`; interpolated from `LAST_LEVEL` beyond it.
    pub fn sample(&self, face: u8, level: u8, x0: i32, y0: i32, side: usize, radius_m: f32, ground: GroundFn) -> Vec<Eroded> {
        let mut out = vec![Eroded::default(); side * side];
        if level < FIRST_LEVEL {
            return out;
        }
        let depth = level.min(LAST_LEVEL);
        let scale = 1.0 / f64::from(1u32 << (level - depth));
        let size = f64::from((1i32 << depth) * SPAN);
        let tile = |p: f64| (p / f64::from(SPAN)).floor() as i32;
        let open = |face: u8, px: f64, py: f64| {
            let key = Key { face, level: depth, x: tile(px), y: tile(py) };
            (key, self.field(key, radius_m, ground))
        };
        // Pixels just outside a tile belong to its margin, so the tile on either side will do.
        let read = |(key, field): &(Key, Arc<Field>), px: f64, py: f64| {
            let local = |p: f64, t: i32| p - f64::from(t * SPAN) + MARGIN as f64;
            field.at(local(px, key.x), local(py, key.y))
        };
        // The square is a tile and its outline: the field of its middle covers it.
        let middle = |p: i32| (f64::from(p) + 0.5 * side as f64) * scale;
        let own = open(face, middle(x0), middle(y0));
        let edge = |p: f64| 1.0 - (p / size * 2.0 - 1.0).abs();
        let position = |i: usize, j: usize| (f64::from(x0 + i as i32) * scale, f64::from(y0 + j as i32) * scale);
        out.par_chunks_exact_mut(side).enumerate().for_each(|(j, row)| {
            for (i, out) in row.iter_mut().enumerate() {
                let (px, py) = position(i, j);
                *out = read(&own, px, py);
            }
        });

        // Along the edges of the cube, blend with the faces next door.
        let last = side - 1;
        let ends = [position(0, 0), position(last, last)];
        if ends.iter().all(|&(px, py)| edge(px).min(edge(py)) >= SEAM) {
            return out;
        }
        let mut others: Vec<(Key, Arc<Field>)> = Vec::new();
        for j in 0..side {
            for i in 0..side {
                let (px, py) = position(i, j);
                if edge(px).min(edge(py)) >= SEAM {
                    continue;
                }
                blend_faces(&mut out[j * side + i], face, (px, py), size, |other, qx, qy| {
                    let at = others.iter().position(|(k, _)| inside(k, other, qx, qy)).unwrap_or_else(|| {
                        others.push(open(other, qx, qy));
                        others.len() - 1
                    });
                    read(&others[at], qx, qy)
                });
            }
        }
        out
    }
}

impl Field {
    /// Value at a position in pixels of the field, with cubic interpolation of the relief.
    #[inline]
    fn at(&self, x: f64, y: f64) -> Eroded {
        let clamp = |p: f64| p.clamp(1.0, (SIDE - 3) as f64);
        let (x, y) = (clamp(x), clamp(y));
        let (ix, iy) = (x as usize, y as usize);
        let (fx, fy) = ((x - ix as f64) as f32, (y - iy as f64) as f32);
        let i = iy * SIDE + ix;
        if fx < 1e-4 && fy < 1e-4 {
            return Eroded { relief_m: self.relief[i], log_flow: self.flow[i].max(1.0).log2() };
        }
        let (wx, wy) = (cubic(fx), cubic(fy));
        let mut relief_m = 0.0;
        for (row, wy) in wy.iter().enumerate() {
            let start = i + row * SIDE - SIDE - 1;
            let r = &self.relief[start..start + 4];
            relief_m += wy * (r[0] * wx[0] + r[1] * wx[1] + r[2] * wx[2] + r[3] * wx[3]);
        }
        let near = i + (fx > 0.5) as usize + if fy > 0.5 { SIDE } else { 0 };
        Eroded { relief_m, log_flow: self.flow[near].max(1.0).log2() }
    }
}

/// Whether the field `k` covers a point of a face.
#[inline]
fn inside(k: &Key, face: u8, px: f64, py: f64) -> bool {
    let near = |p: f64, t: i32| p >= f64::from(t * SPAN) - 2.0 && p <= f64::from((t + 1) * SPAN) + 2.0;
    k.face == face && near(px, k.x) && near(py, k.y)
}

/// Blends the relief `here`, at `(px, py)` of a face, with that `read` on the faces next door.
#[inline]
pub(crate) fn blend_faces(here: &mut Eroded, face: u8, (px, py): (f64, f64), size: f64, mut read: impl FnMut(u8, f64, f64) -> Eroded) {
    let d = cube_point(face, px / size * 2.0 - 1.0, py / size * 2.0 - 1.0);
    let weight = |u: f64, v: f64| ((1.0 + SEAM - u.abs().max(v.abs())) / (2.0 * SEAM)).clamp(0.0, 1.0) as f32;
    let mut total = weight(px / size * 2.0 - 1.0, py / size * 2.0 - 1.0);
    here.relief_m *= total;
    here.log_flow *= total;
    for other in (0..6u8).filter(|&f| f != face) {
        let Some((u, v)) = on_face(other, d) else { continue };
        let w = weight(u, v);
        if w <= 0.0 {
            continue;
        }
        let e = read(other, (u + 1.0) * 0.5 * size, (v + 1.0) * 0.5 * size);
        here.relief_m += e.relief_m * w;
        here.log_flow += e.log_flow * w;
        total += w;
    }
    here.relief_m /= total.max(1e-6);
    here.log_flow /= total.max(1e-6);
}

/// Deterministic pseudo-random bits.
#[inline]
fn hash(x: i32, y: i32) -> u32 {
    let mut v = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA6B);
    v = (v ^ (v >> 15)).wrapping_mul(0x2C1B_3C6D);
    v = (v ^ (v >> 12)).wrapping_mul(0x297A_2D39);
    v ^ (v >> 15)
}

/// The same as a number in `[0, 1)`.
#[inline]
fn hash01(x: i32, y: i32) -> f32 {
    (hash(x, y) >> 8) as f32 / (1u32 << 24) as f32
}

/// How far rock stands as bare walls at a level: coarse pixels only see mountainsides.
#[inline]
fn walls_at(level: u8) -> f32 {
    smoothstep(6.5, 9.5, f32::from(level))
}

impl Ground {
    /// Share of high mountains, whose rock breaks before water can wear it, in `[0, 1]`.
    #[inline(always)]
    fn wild(&self) -> f32 {
        smoothstep(0.15, 0.6, self.rugged)
    }
}

/// Smooth random number in `[0, 1]`, at a place counted in the size of its zones.
#[inline]
fn zone(x: f64, y: f64) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (u, v) = (smoothstep(0.0, 1.0, (x - ix) as f32), smoothstep(0.0, 1.0, (y - iy) as f32));
    let at = |i: i32, j: i32| hash01(ix as i32 + i, iy as i32 + j);
    let (top, bottom) = (at(0, 0) + (at(1, 0) - at(0, 0)) * u, at(0, 1) + (at(1, 1) - at(0, 1)) * u);
    top + (bottom - top) * v
}

/// Relief `here` of a pixel, once brought to the face of rock that holds it.
///
/// Joints split hard rock into blocks of all sizes. Each of them breaks along one plane, which follows the
/// mountainside inherited from the parent, a little steeper or gentler & turned to one side: edges stand where
/// two of them meet.
#[inline]
fn face_at(field: &Field, up: Key, x: i32, y: i32, pixel_m: f32, here: f32) -> f32 {
    const CELL: i32 = 2 * FACE;
    let (cx, cy) = (x.div_euclid(CELL), y.div_euclid(CELL));
    // Other faces at every level
    let salt = i32::from(up.level) * 7919 + 15_135;
    let share = |bits: u32, shift: u32| ((bits >> shift) & 0xFF) as f32 / 255.0;
    let (mut best, mut near, mut bits) = (f32::MAX, [0.0f32; 2], 0u32);
    for j in -1..=1 {
        for i in -1..=1 {
            let r = hash(cx + i + salt, cy + j - salt);
            let to = |c: i32, p: i32, r: f32| (c * CELL - p) as f32 + (0.2 + 0.6 * r) * CELL as f32;
            let to = [to(cx + i, x, share(r, 0)), to(cy + j, y, share(r, 8))];
            // Some blocks are much larger than others.
            let d = (to[0] * to[0] + to[1] * to[1]) * (1.0 / (CELL * CELL) as f32) - 0.4 * share(r, 16);
            if d < best {
                (best, near, bits) = (d, to, r);
            }
        }
    }
    let middle = [f64::from(x) + f64::from(near[0]), f64::from(y) + f64::from(near[1])];
    let local = |p: f64, t: i32| p * 0.5 - f64::from(t * SPAN) + MARGIN as f64;
    let (sx, sy) = (local(middle[0], up.x), local(middle[1], up.y));
    let at = |dx: f64, dy: f64| field.mean_of(&field.relief, sx + dx, sy + dy);
    // Per pixel of this level
    let fall = [(at(2.0, 0.0) - at(-2.0, 0.0)) * 0.125, (at(0.0, 2.0) - at(0.0, -2.0)) * 0.125];
    let steep = fall[0].hypot(fall[1]) / pixel_m;
    // Joints are far apart in some places, and close together in others.
    let [zx, zy] = middle.map(|p| p * f64::from(pixel_m) / f64::from(JOINTS_M));
    let broken = 0.1 + 3.0 * zone(zx, zy).powi(2);
    let own = bits.wrapping_mul(0x9E37_79B1);
    let vary = |shift: u32, size: f32| (share(own, shift) - 0.5) * size * broken;
    let (tilt, turn) = (1.0 + vary(8, 0.6), vary(0, 1.4));
    let plane = at(0.0, 0.0) - (fall[0] * tilt - fall[1] * turn) * near[0] - (fall[1] * tilt + fall[0] * turn) * near[1];
    // None strays far from the mountainside.
    let off = plane - here;
    let off = off / (1.0 + (off / (0.3 * CELL as f32 * pixel_m)).powi(2)).sqrt();
    // Coarse pixels only see gentle slopes.
    let (level, walls) = (f32::from(up.level + 1), walls_at(up.level + 1));
    let gentle = 0.08 + 0.20 * smoothstep(4.5, 7.5, level) + 0.30 * walls;
    here + off * smoothstep(gentle, gentle + 0.22 + 0.15 * walls, steep)
}

/// How fast a pixel wears, and the slope it holds. `steep` is that of the ground.
#[inline]
fn rock_at(g: &Ground, h: f32, steep: f32, pixel_m: f32, level: u8) -> (f32, f32) {
    let steepness = (TALUS + FINE_TALUS * smoothstep(6.0, 11.0, f32::from(level))) / MEAN_TALUS;
    // Coarse pixels see the average of many beds.
    let span = (0.15 * pixel_m).clamp(8.0, 700.0);
    let rock = RockTables::get().blend(g.suite, g.top_m - h, span);
    let hill = rock.talus * steepness;
    // Bare rock stands in walls, what falls from them lies in even slopes at their foot.
    let fine = walls_at(level) * g.wild();
    let bare = hill * (1.0 + 1.5 * smoothstep(0.9, 1.45, rock.talus) * fine);
    let loose = hill + (hill.min(SCREE) - hill) * fine;
    let talus = loose + (bare - loose) * smoothstep(0.62, 0.92, steep);
    ((rock.erodibility * (1.0 / 0.95)).sqrt(), talus)
}

/// Smoothing of the ground, `hollow` being how far it lies below its surroundings. In high mountains, debris &
/// snow lie in even slopes, while the ridges of bare rock stay sharp.
#[inline(always)]
fn creep(hollow: f32, wet: f32, walls: f32, talus: f32) -> f32 {
    let rock = if hollow > 0.0 { CREEP } else { 0.0 };
    let wild = DRIFT + (rock - DRIFT) * smoothstep(0.65, 1.2, talus);
    hollow * (CREEP + (wild - CREEP) * walls + WANDER * wet)
}

/// Strength of running water, `idle` & `gather` being those of its level. The trickles of a wall have none: water
/// gathers in a few deep gullies.
#[inline(always)]
fn strength(water: f32, idle: f32, gather: f32) -> f32 {
    positive(water - idle).sqrt() * (1.0 + gather)
}

/// Flow that leaves the rock as it is (pixels).
#[inline]
fn idle_water(level: u8) -> f32 {
    12.0 * (1u32 << level.saturating_sub(8)) as f32 * walls_at(level)
}

/// How much faster the others cut, on slopes of a few hundred meters.
#[inline]
fn gathering(level: u8) -> f32 {
    let level = f32::from(level);
    3.0 * smoothstep(7.0, 8.0, level) * (1.0 - smoothstep(9.5, 11.0, level))
}

/// Catmull-Rom weights.
#[inline]
fn cubic(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    ]
}

/// Direction of a pixel of the whole face, in double precision.
pub fn fine_pixel_dir(face: u8, level: u8, x: i32, y: i32) -> [f64; 3] {
    let step = 2.0 / f64::from((1i32 << level) * SPAN);
    let p = cube_point(face, -1.0 + f64::from(x) * step, -1.0 + f64::from(y) * step);
    let inv = 1.0 / (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    p.map(|c| c * inv)
}

/// Direction of a pixel of the whole face.
pub fn pixel_dir(face: u8, level: u8, x: i32, y: i32) -> Vec3 {
    let step = 2.0 / f64::from((1i32 << level) * SPAN);
    cube_to_sphere_f64(face, -1.0 + f64::from(x) * step, -1.0 + f64::from(y) * step)
}

/// Height & flow of a pixel before its erosion.
#[inline]
pub(crate) fn start_at(g: &Ground, parent: Option<(Key, &Field)>, x: i32, y: i32, pixel_m: f32) -> (f32, f32) {
    let amp = ROUGHNESS * 5.0 * pixel_m;
    let mut q = 1.0f32;
    // Uneven ground from pixel to pixel keeps streams from following the grid.
    let grain = (hash01(x, y) - 0.5) * GRAIN * pixel_m * (0.04 + g.rugged);
    let mut relief = g.uplift_m + grain;
    if let Some((up, field)) = parent {
        let local = |p: i32, t: i32| f64::from(p) * 0.5 - f64::from(t * SPAN) + MARGIN as f64;
        let (px, py) = (local(x, up.x), local(y, up.y));
        // Twisting it a little at every level leaves no trace of the grid it was carved on.
        let bent = |w: f32| f64::from((w * WARP).clamp(-1.2, 1.2));
        let (px, py) = (px + bent(g.warp[0]), py + bent(g.warp[1]));
        let e = field.at(px, py);
        // The flow of a parent pixel splits over the two children side by side.
        q = 2.0 * field.flow_at(px, py);
        // Water smooths its bed; everything else gets rougher at every scale.
        let bed = 1.0 - 0.60 * smoothstep(40.0, 1200.0, q);
        // Faces of rock take the place of this roughness.
        let wild = g.wild();
        let mut from_m = e.relief_m;
        if up.level + 1 == CREST_LEVEL && g.uplift_m > 0.0 {
            let crest_m = g.walls.floor_m + g.uplift_m.min(CREST_SHARE * (g.walls.ceil_m - g.walls.floor_m));
            from_m = from_m.max(crest_m - g.base_m.max(0.0));
        }
        relief = from_m + (g.noise * amp * g.rugged * (1.0 - walls_at(up.level + 1) * wild) + grain) * bed;
        if up.level + 1 >= FACES_FROM && wild > 0.0 {
            // Large streams have cut through them.
            let share = wild * (1.0 - smoothstep(30.0, 300.0, q));
            relief += (face_at(field, up, x, y, pixel_m, relief) - relief) * share;
        }
    }
    // The sea stops erosion at its surface, whatever its depth.
    (g.in_valleys(g.base_m.max(0.0) + relief * g.active), q)
}

fn erode(key: Key, parent: Option<(Key, &Field)>, radius_m: f32, ground: GroundFn) -> Field {
    let steps = if parent.is_some() { STEPS } else { FIRST_STEPS };
    let pad = MARGIN + REACH * steps + SLUMPS + LOOKS;
    let side = TILE_TEX_RES + 2 * pad;
    let (x0, y0) = (key.x * SPAN - pad as i32, key.y * SPAN - pad as i32);
    let base = ground(key.face, key.level, x0, y0, side);
    let pixel_m = 2.0 / ((1i32 << key.level) * SPAN) as f32 * 0.7854 * radius_m;

    let mut height = vec![0.0f32; side * side];
    let mut flow = vec![1.0f32; side * side];
    height.par_chunks_exact_mut(side).zip(flow.par_chunks_exact_mut(side)).enumerate().for_each(|(j, (h, q))| {
        for i in 0..side {
            (h[i], q[i]) = start_at(&base[j * side + i], parent, x0 + i as i32, y0 + j as i32, pixel_m);
        }
    });

    let mut spread = vec![0.0f32; side * side];
    let mut drop = vec![0.0f32; side * side];
    let mut next_flow = flow.clone();
    let mut next_height = height.clone();
    let inv = 1.0 / pixel_m;
    let inner = 1..side - 1;
    // How fast each pixel wears & the slope it holds, from the bed that is bare there.
    let mut erodible = vec![1.0f32; side * side];
    let mut talus = vec![TALUS; side * side];
    let (idle, gather, walls) = (idle_water(key.level), gathering(key.level), walls_at(key.level));
    // Written as one simple loop per neighbor, which the compiler turns into SIMD code.
    for step in 0..steps {
        if step % ROCK_STEPS == 0 {
            erodible.par_chunks_exact_mut(side).zip(talus.par_chunks_exact_mut(side)).enumerate().for_each(|(j, (k, t))| {
                for i in 0..side {
                    let at = j * side + i;
                    let g = &base[at];
                    if g.active <= 0.0 {
                        continue;
                    }
                    let steep = card::steep_at(|k| height[k], at, side, pixel_m);
                    (k[i], t[i]) = rock_at(g, height[at], steep, pixel_m, key.level);
                }
            });
        }
        // Where water goes: mostly down the steepest slopes.
        spread.par_chunks_exact_mut(side).zip(drop.par_chunks_exact_mut(side)).enumerate().for_each(|(j, (sum, best))| {
            if j == 0 || j == side - 1 {
                return;
            }
            let sum = &mut sum[inner.clone()];
            let best = &mut best[inner.clone()];
            sum.fill(1e-20);
            best.fill(0.0);
            let mid = &height[j * side..][inner.clone()];
            for n in &NEIGHBORS {
                let near = n.row(&height, side, j);
                let scale = inv * n.closeness;
                for (((s, b), h), o) in sum.iter_mut().zip(best.iter_mut()).zip(mid).zip(near) {
                    let slope = positive((h - o) * scale);
                    *s += n.share * slope * slope;
                    *b = if slope > *b { slope } else { *b };
                }
            }
            for s in sum {
                *s = 1.0 / *s;
            }
        });
        next_flow
            .par_chunks_exact_mut(side)
            .zip(next_height.par_chunks_exact_mut(side))
            .enumerate()
            .for_each_init(
                || [vec![0.0f32; side - 2], vec![0.0f32; side - 2], vec![0.0f32; side - 2]],
                |[slide, mean, lowest], (j, (water, out))| {
                    if j == 0 || j == side - 1 {
                        return;
                    }
                    let water = &mut water[inner.clone()];
                    let out = &mut out[inner.clone()];
                    let mid = &height[j * side..][inner.clone()];
                    water.fill(1.0);
                    slide.fill(0.0);
                    mean.fill(0.0);
                    lowest.fill(f32::MAX);
                    for n in &NEIGHBORS {
                        let near = n.row(&height, side, j);
                        let (share, flow) = (n.row(&spread, side, j), n.row(&flow, side, j));
                        let own = &talus[j * side..][inner.clone()];
                        let theirs = n.row(&talus, side, j);
                        let scale = inv * n.closeness;
                        for (((w, h), o), (s, q)) in water.iter_mut().zip(mid).zip(near).zip(share.iter().zip(flow)) {
                            let rise = positive((o - h) * scale);
                            *w += n.share * q * s * rise * rise;
                        }
                        for ((((m, l), t), (h, own)), (o, theirs)) in
                            mean.iter_mut().zip(lowest.iter_mut()).zip(slide.iter_mut()).zip(mid.iter().zip(own)).zip(near.iter().zip(theirs))
                        {
                            // The higher of the two crumbles onto the other.
                            let slope = (o - h) * scale;
                            *t += positive(slope - theirs) - positive(-slope - own);
                            *m += n.weight * o;
                            *l = if *o < *l { *o } else { *l };
                        }
                    }
                    let drop = &drop[j * side..][inner.clone()];
                    let base = &base[j * side..][inner.clone()];
                    let erodible = &erodible[j * side..][inner.clone()];
                    let talus = &talus[j * side..][inner.clone()];
                    for i in 0..side - 2 {
                        let h = mid[i];
                        let g = &base[i];
                        let wild = g.wild();
                        // Implicit step of `dh/dt = -K sqrt(Q) slope`: never cuts below the outlet.
                        let cut = INCISION * erodible[i] * (0.12 + 0.88 * g.rugged) * strength(water[i], idle * wild, gather * wild);
                        // Inland rivers stay above the sea in proportion to the altitude of the region.
                        let floor = FLOOR * g.base_m + 1.0;
                        // Under the sea, `floor` may be 0.
                        let cut = if floor > 0.0 { cut * ((h - floor) / floor).clamp(0.0, 1.0) } else { 0.0 };
                        let mut dh = -drop[i] * pixel_m * cut / (1.0 + cut);
                        dh += ROCKFALL * pixel_m * slide[i];
                        let wet = ((water[i] - 60.0) * (1.0 / 1500.0)).clamp(0.0, 1.0);
                        dh += creep(mean[i] - h, wet, walls * wild, talus[i]);
                        // Sediment fills the hollows, so that water always finds its way out.
                        dh += positive(lowest[i] - h) * 0.7;
                        out[i] = h + dh * g.active;
                    }
                },
            );
        std::mem::swap(&mut height, &mut next_height);
        std::mem::swap(&mut flow, &mut next_flow);
    }
    for _ in 0..SLUMPS {
        slump(&height, &mut next_height, &talus, &base, side, pixel_m);
        std::mem::swap(&mut height, &mut next_height);
    }

    let mut field = Field { relief: Vec::with_capacity(SIDE * SIDE), flow: Vec::with_capacity(SIDE * SIDE), base: Vec::with_capacity(SIDE * SIDE) };
    let trim = pad - MARGIN;
    for j in trim..trim + SIDE {
        let row = j * side + trim..j * side + trim + SIDE;
        field.relief.extend(height[row.clone()].iter().zip(&base[row.clone()]).map(|(h, g)| g.in_valleys(*h) - g.base_m.max(0.0)));
        field.flow.extend_from_slice(&flow[row.clone()]);
        field.base.extend(base[row].iter().map(|g| g.base_m));
    }
    recycle_ground(base);
    field
}

/// Lets slopes steeper than their rock can hold fall onto the ground below. What falls is not lost.
fn slump(height: &[f32], out: &mut [f32], talus: &[f32], base: &[Ground], side: usize, pixel_m: f32) {
    let (inv, inner) = (1.0 / pixel_m, 1..side - 1);
    out.par_chunks_exact_mut(side).enumerate().for_each_init(
        || vec![0.0f32; side - 2],
        |slide, (j, out)| {
            if j == 0 || j == side - 1 {
                return;
            }
            let (mid, own) = (&height[j * side..][inner.clone()], &talus[j * side..][inner.clone()]);
            slide.fill(0.0);
            for n in &NEIGHBORS {
                let scale = inv * n.closeness;
                let near = n.row(height, side, j).iter().zip(n.row(talus, side, j));
                for ((t, (h, own)), (o, theirs)) in slide.iter_mut().zip(mid.iter().zip(own)).zip(near) {
                    let slope = (o - h) * scale;
                    *t += positive(slope - theirs) - positive(-slope - own);
                }
            }
            for ((out, h), (t, g)) in out[inner.clone()].iter_mut().zip(mid).zip(slide.iter().zip(&base[j * side..][inner.clone()])) {
                *out = h + ROCKFALL * pixel_m * t * g.active;
            }
        },
    );
}

#[inline(always)]
fn positive(x: f32) -> f32 {
    if x > 0.0 { x } else { 0.0 }
}

struct Neighbor {
    dx: usize, // 0, 1 or 2 for left, same column, right
    dy: usize,
    /// Inverse of the distance, in pixels.
    closeness: f32,
    /// Share of water, compared with a side of the pixel.
    share: f32,
    /// Weight in the average of the surroundings.
    weight: f32,
}

const fn side_neighbor(dx: usize, dy: usize) -> Neighbor {
    Neighbor { dx, dy, closeness: 1.0, share: 1.0, weight: 2.0 / 12.0 }
}

const fn corner_neighbor(dx: usize, dy: usize) -> Neighbor {
    Neighbor { dx, dy, closeness: std::f32::consts::FRAC_1_SQRT_2, share: 0.7, weight: 1.0 / 12.0 }
}

const NEIGHBORS: [Neighbor; 8] = [
    side_neighbor(0, 1),
    side_neighbor(2, 1),
    side_neighbor(1, 0),
    side_neighbor(1, 2),
    corner_neighbor(0, 0),
    corner_neighbor(2, 0),
    corner_neighbor(0, 2),
    corner_neighbor(2, 2),
];

impl Neighbor {
    /// Values of this neighbor for the inner pixels of row `j`.
    #[inline(always)]
    fn row<'a>(&self, v: &'a [f32], side: usize, j: usize) -> &'a [f32] {
        &v[(j + self.dy - 1) * side + self.dx..][..side - 2]
    }
}

impl Field {
    /// Bilinear flow at a position in pixels of the field.
    #[inline]
    fn flow_at(&self, x: f64, y: f64) -> f32 {
        self.mean_of(&self.flow, x, y)
    }

    /// Bilinear value of `f`, one of the maps of the field, at a position in pixels.
    #[inline]
    fn mean_of(&self, f: &[f32], x: f64, y: f64) -> f32 {
        let clamp = |p: f64| p.clamp(0.0, (SIDE - 2) as f64);
        let (x, y) = (clamp(x), clamp(y));
        let (ix, iy) = (x as usize, y as usize);
        let (fx, fy) = ((x - ix as f64) as f32, (y - iy as f64) as f32);
        let i = iy * SIDE + ix;
        let top = f[i] + (f[i + 1] - f[i]) * fx;
        let bottom = f[i + SIDE] + (f[i + SIDE + 1] - f[i + SIDE]) * fx;
        top + (bottom - top) * fy
    }

    /// Bilinear altitude of dry land at a position in pixels of the field, 0 on the sea.
    #[inline]
    pub(crate) fn ground_at(&self, x: f32, y: f32) -> f32 {
        let clamp = |p: f32| p.clamp(0.0, (SIDE - 2) as f32);
        let (x, y) = (clamp(x), clamp(y));
        let (ix, iy) = (x as usize, y as usize);
        let (fx, fy) = (x - ix as f32, y - iy as f32);
        let at = |i: usize| self.relief[i] + self.base[i].max(0.0);
        let i = iy * SIDE + ix;
        let top = at(i) + (at(i + 1) - at(i)) * fx;
        let bottom = at(i + SIDE) + (at(i + SIDE + 1) - at(i + SIDE)) * fx;
        top + (bottom - top) * fy
    }
}
