//! Erosion one pixel at a time, as the graphics card runs it: the same operations in the same order as `erode`,
//! whose loops are written for the processor.
use super::*;

/// Erosion of a square, whose two states of the ground take turns.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Slope {
    pub base: *const Ground,
    pub parent: *const Field,
    pub up: Key,
    pub height: *mut f32,
    pub next_height: *mut f32,
    pub flow: *mut f32,
    pub next_flow: *mut f32,
    pub spread: *mut f32,
    pub drop: *mut f32,
    pub erodible: *mut f32,
    pub talus: *mut f32,
    pub relief_out: *mut f32,
    pub flow_out: *mut f32,
    /// Altitude before erosion, which woods need too
    pub base_out: *mut f32,
    pub x0: i32,
    pub y0: i32,
    pub side: i32,
    pub level: i32,
    pub pixel_m: f32,
    pub trim: i32,
}

/// Margin, side of the square & number of steps for a level.
pub(crate) fn frame(level: u8) -> (usize, usize, usize) {
    let steps = if level > FIRST_LEVEL { STEPS } else { FIRST_STEPS };
    let pad = MARGIN + REACH * steps + SLUMPS + LOOKS;
    (pad, TILE_TEX_RES + 2 * pad, steps)
}
/// Largest of these squares, that of the first level
pub(crate) const SIDE_MOST: usize = TILE_TEX_RES + 2 * (MARGIN + REACH * FIRST_STEPS + SLUMPS + LOOKS);
pub(crate) const FIELD: usize = SIDE;
pub(crate) const FALLS: usize = SLUMPS;
pub(crate) const ROCKS_EVERY: usize = ROCK_STEPS;
pub(crate) const KEPT: usize = MAX_FIELDS;

pub(crate) fn pixel_m(level: u8, radius_m: f32) -> f32 {
    2.0 / ((1i32 << level) * SPAN) as f32 * 0.7854 * radius_m
}

impl Key {
    pub(crate) fn up(self) -> Option<Self> {
        (self.level > FIRST_LEVEL).then(|| Self { face: self.face, level: self.level - 1, x: self.x >> 1, y: self.y >> 1 })
    }

    /// Finest field under a tile, if there is one.
    pub(crate) fn under(face: u8, level: u8, tx: u32, ty: u32) -> Option<Self> {
        let depth = level.min(LAST_LEVEL);
        (level >= FIRST_LEVEL).then(|| Self { face, level: depth, x: (tx >> (level - depth)) as i32, y: (ty >> (level - depth)) as i32 })
    }

    /// Position in the field of a pixel of the whole face at `level`.
    #[inline]
    pub(crate) fn place(&self, level: u8, px: i32, py: i32) -> (f32, f32) {
        let scale = 1.0 / f64::from(1u32 << (level - self.level));
        let local = |p: i32, t: i32| (f64::from(p) * scale - f64::from(t * SPAN) + MARGIN as f64) as f32;
        (local(px, self.x), local(py, self.y))
    }
}

impl Field {
    pub(crate) fn from_parts(relief: Vec<f32>, flow: Vec<f32>, base: Vec<f32>) -> Self {
        Self { relief, flow, base }
    }
}

impl Slope {
    #[inline]
    fn inner(&self, k: usize) -> bool {
        let (side, i, j) = (self.side as usize, k % self.side as usize, k / self.side as usize);
        i > 0 && j > 0 && i < side - 1 && j < side - 1
    }
    #[inline]
    fn near(&self, k: usize, n: &Neighbor) -> usize {
        k + n.dy * self.side as usize + n.dx - self.side as usize - 1
    }
}

pub(crate) unsafe fn start(s: &Slope, k: usize) {
    let side = s.side as usize;
    let parent = (!s.parent.is_null()).then(|| (s.up, &*s.parent));
    let (h, q) = start_at(&*s.base.add(k), parent, s.x0 + (k % side) as i32, s.y0 + (k / side) as i32, s.pixel_m);
    (*s.height.add(k), *s.next_height.add(k), *s.flow.add(k), *s.next_flow.add(k)) = (h, h, q, q);
}

/// Slope of the ground at a pixel of a square.
#[inline]
pub(super) fn steep_at(height: impl Fn(usize) -> f32, k: usize, side: usize, pixel_m: f32) -> f32 {
    let (i, j) = (k % side, k / side);
    if i == 0 || j == 0 || i == side - 1 || j == side - 1 {
        return 0.0;
    }
    (height(k + 1) - height(k - 1)).hypot(height(k + side) - height(k - side)) / (2.0 * pixel_m)
}

pub(crate) unsafe fn rocks(s: &Slope, k: usize) {
    let g = &*s.base.add(k);
    let (mut erodible, mut talus) = (1.0f32, TALUS);
    if g.active > 0.0 {
        let steep = steep_at(|at| *s.height.add(at), k, s.side as usize, s.pixel_m);
        (erodible, talus) = rock_at(g, *s.height.add(k), steep, s.pixel_m, s.level as u8);
    }
    (*s.erodible.add(k), *s.talus.add(k)) = (erodible, talus);
}

pub(crate) unsafe fn slopes(s: &Slope, k: usize) {
    if !s.inner(k) {
        (*s.spread.add(k), *s.drop.add(k)) = (0.0, 0.0);
        return;
    }
    let (inv, h) = (1.0 / s.pixel_m, *s.height.add(k));
    let (mut sum, mut best) = (1e-20f32, 0.0f32);
    for n in &NEIGHBORS {
        let slope = positive((h - *s.height.add(s.near(k, n))) * (inv * n.closeness));
        sum += n.share * slope * slope;
        best = if slope > best { slope } else { best };
    }
    (*s.spread.add(k), *s.drop.add(k)) = (1.0 / sum, best);
}

pub(crate) unsafe fn water(s: &Slope, k: usize) {
    let h = *s.height.add(k);
    if !s.inner(k) {
        return;
    }
    let (inv, own) = (1.0 / s.pixel_m, *s.talus.add(k));
    let (mut water, mut slide, mut mean, mut lowest) = (1.0f32, 0.0f32, 0.0f32, f32::MAX);
    for n in &NEIGHBORS {
        let at = s.near(k, n);
        let (o, share, flow, theirs) = (*s.height.add(at), *s.spread.add(at), *s.flow.add(at), *s.talus.add(at));
        let scale = inv * n.closeness;
        let rise = positive((o - h) * scale);
        water += n.share * flow * share * rise * rise;
        let slope = (o - h) * scale;
        slide += positive(slope - theirs) - positive(-slope - own);
        mean += n.weight * o;
        lowest = if o < lowest { o } else { lowest };
    }
    let g = &*s.base.add(k);
    let wild = g.wild();
    let level = s.level as u8;
    let cut = INCISION * *s.erodible.add(k) * (0.12 + 0.88 * g.rugged) * strength(water, idle_water(level) * wild, gathering(level) * wild);
    let floor = FLOOR * g.base_m + 1.0;
    let cut = if floor > 0.0 { cut * ((h - floor) / floor).clamp(0.0, 1.0) } else { 0.0 };
    let mut dh = -*s.drop.add(k) * s.pixel_m * cut / (1.0 + cut);
    dh += ROCKFALL * s.pixel_m * slide;
    let wet = ((water - 60.0) * (1.0 / 1500.0)).clamp(0.0, 1.0);
    dh += creep(mean - h, wet, walls_at(level) * wild, own);
    dh += positive(lowest - h) * 0.7;
    *s.next_height.add(k) = h + dh * g.active;
    *s.next_flow.add(k) = water;
}

pub(crate) unsafe fn falls(s: &Slope, k: usize) {
    if !s.inner(k) {
        return;
    }
    let (inv, h, own) = (1.0 / s.pixel_m, *s.height.add(k), *s.talus.add(k));
    let mut slide = 0.0f32;
    for n in &NEIGHBORS {
        let at = s.near(k, n);
        let slope = (*s.height.add(at) - h) * (inv * n.closeness);
        slide += positive(slope - *s.talus.add(at)) - positive(-slope - own);
    }
    *s.next_height.add(k) = h + ROCKFALL * s.pixel_m * slide * (*s.base.add(k)).active;
}

/// `flow` is the last one, whichever state of the ground comes last.
pub(crate) unsafe fn trim(s: &Slope, k: usize) {
    let at = (k / SIDE + s.trim as usize) * s.side as usize + k % SIDE + s.trim as usize;
    let g = &*s.base.add(at);
    *s.relief_out.add(k) = g.in_valleys(*s.height.add(at)) - g.base_m.max(0.0);
    *s.flow_out.add(k) = *s.flow.add(at);
    *s.base_out.add(k) = g.base_m;
}

/// Relief of a square of pixels, read in fields that are all there: that of the square first, then those of the
/// faces next door.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Reading {
    pub fields: *const (Key, *const Field),
    pub count: i32,
    pub face: i32,
    pub level: i32,
    pub x0: i32,
    pub y0: i32,
    pub side: i32,
}

/// Fields that `Terrain::sample` reads for a square, in its order.
pub(crate) fn wanted(face: u8, level: u8, x0: i32, y0: i32, side: usize) -> Vec<Key> {
    if level < FIRST_LEVEL {
        return Vec::new();
    }
    let depth = level.min(LAST_LEVEL);
    let scale = 1.0 / f64::from(1u32 << (level - depth));
    let size = f64::from((1i32 << depth) * SPAN);
    let tile = |p: f64| (p / f64::from(SPAN)).floor() as i32;
    let middle = |p: i32| (f64::from(p) + 0.5 * side as f64) * scale;
    let mut out = vec![Key { face, level: depth, x: tile(middle(x0)), y: tile(middle(y0)) }];
    let edge = |p: f64| 1.0 - (p / size * 2.0 - 1.0).abs();
    let position = |i: usize, j: usize| (f64::from(x0 + i as i32) * scale, f64::from(y0 + j as i32) * scale);
    let ends = [position(0, 0), position(side - 1, side - 1)];
    if ends.iter().all(|&(px, py)| edge(px).min(edge(py)) >= SEAM) {
        return out;
    }
    for j in 0..side {
        for i in 0..side {
            let (px, py) = position(i, j);
            if edge(px).min(edge(py)) >= SEAM {
                continue;
            }
            blend_faces(&mut Eroded::default(), face, (px, py), size, |other, qx, qy| {
                if !out[1..].iter().any(|k| inside(k, other, qx, qy)) {
                    out.push(Key { face: other, level: depth, x: tile(qx), y: tile(qy) });
                }
                Eroded::default()
            });
        }
    }
    out
}

pub(crate) unsafe fn relief_at(r: &Reading, k: usize) -> Eroded {
    if r.count == 0 {
        return Eroded::default();
    }
    let level = r.level as u8;
    let depth = level.min(LAST_LEVEL);
    let scale = 1.0 / f64::from(1u32 << (level - depth));
    let size = f64::from((1i32 << depth) * SPAN);
    let read = |(key, field): &(Key, *const Field), px: f64, py: f64| {
        let local = |p: f64, t: i32| p - f64::from(t * SPAN) + MARGIN as f64;
        (**field).at(local(px, key.x), local(py, key.y))
    };
    let (px, py) = (f64::from(r.x0 + (k as i32) % r.side) * scale, f64::from(r.y0 + (k as i32) / r.side) * scale);
    let mut here = read(&*r.fields, px, py);
    let edge = |p: f64| 1.0 - (p / size * 2.0 - 1.0).abs();
    if edge(px).min(edge(py)) < SEAM {
        blend_faces(&mut here, r.face as u8, (px, py), size, |other, qx, qy| {
            for n in 1..r.count as usize {
                let f = &*r.fields.add(n);
                if inside(&f.0, other, qx, qy) {
                    return read(f, qx, qy);
                }
            }
            #[cfg(feature = "kernel")]
            world_core::missing(1 << 62);
            Eroded::default()
        });
    }
    here
}

/// Place in a field of a pixel of its face, if it lies there.
pub(crate) fn place_in(key: &Key, x: i32, y: i32) -> Option<usize> {
    let (i, j) = (x - key.x * SPAN + MARGIN as i32, y - key.y * SPAN + MARGIN as i32);
    (i >= 0 && j >= 0 && i < SIDE as i32 && j < SIDE as i32).then(|| j as usize * SIDE + i as usize)
}

/// Relief of one pixel, whose field is anywhere among those given.
pub(crate) unsafe fn relief_among(fields: *const (Key, *const Field), count: usize, face: u8, level: u8, x: i32, y: i32) -> Eroded {
    let tile = |p: i32| ((f64::from(p) + 0.5) / f64::from(SPAN)).floor() as i32;
    let own = Key { face, level, x: tile(x), y: tile(y) };
    let mut list = [(own, std::ptr::null()); 4];
    for n in 0..count {
        let f = &*fields.add(n);
        if f.0 == own {
            list[0].1 = f.1;
        }
    }
    if list[0].1.is_null() {
        #[cfg(feature = "kernel")]
        world_core::missing(1 << 62);
        return Eroded::default();
    }
    // Faces next door
    let size = f64::from((1i32 << level) * SPAN);
    let edge = |p: i32| 1.0 - (f64::from(p) / size * 2.0 - 1.0).abs();
    let mut found = 1;
    if edge(x).min(edge(y)) < SEAM {
        blend_faces(&mut Eroded::default(), face, (f64::from(x), f64::from(y)), size, |other, qx, qy| {
            for n in 0..count {
                let f = &*fields.add(n);
                if found < 4 && inside(&f.0, other, qx, qy) {
                    list[found] = *f;
                    found += 1;
                    break;
                }
            }
            Eroded::default()
        });
    }
    let r = Reading { fields: list.as_ptr(), count: found as i32, face: face.into(), level: level.into(), x0: x, y0: y, side: 1 };
    relief_at(&r, 0)
}
