//! What light needs to know of the relief, for every pixel of a tile: the mesh of the browser is four times coarser.
//!
//! The sun of the map stands still above the point one looks at (see `buildFreeCamera` in app.js), so that the shadows
//! of mountains can be worked out here once and for all: how high the ground rises towards the sun, and how much of
//! the sky it hides all around. Next to a pixel, the ground is that of the tile; around, that of two windows of
//! coarser levels, which neighboring tiles see alike; far away, the eroded relief of coarse levels will do.

use crate::terrain::{pixel_dir, Field, Key, FIRST_LEVEL};
use crate::TILE_TEX_RES;
use world_core::math::Vec3;

/// Bytes per pixel.
pub const BYTES: usize = 4;
/// Horizontal direction of the sun: towards the east & the north.
const SUN: (f32, f32) = (0.790, 0.613);
/// The highest mountains cast no shadow beyond (m).
const FAR_M: f32 = 20_000.0;
/// Steps along a ray in the tile, in the first window, in the second one, then in the fields (pixels of each).
const CLOSE: [i32; 3] = [1, 2, 3];
const NEAR: [f32; 14] = [1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 7.5, 9.0, 11.0, 13.5, 16.5, 20.0, 24.0];
const AROUND_IT: [f32; 12] = [3.3, 4.0, 4.8, 5.7, 6.7, 8.0, 9.5, 11.3, 13.5, 16.5, 20.0, 24.0];
const FURTHER: [f32; 7] = [12.0, 14.0, 16.0, 18.0, 20.0, 23.0, 26.0];
/// The same, for the sky.
const NEAR_SKY: [f32; 5] = [1.5, 3.0, 6.0, 12.0, 22.0];
const AROUND_SKY: [f32; 3] = [5.0, 10.0, 20.0];
const FURTHER_SKY: [f32; 2] = [14.0, 23.0];
/// Windows of a tile, by how many levels they are coarser, and pixels around the tile that they hold.
pub(crate) const WINDOWS: usize = 2;
const COARSER: [u8; WINDOWS] = [2, 5];
const MARGIN: i32 = 26;
/// Pixels of the largest one, per side
pub(crate) const WINDOW_MOST: usize = TILE_TEX_RES / 4 + 2 * MARGIN as usize + 2;
/// Directions in which the sky is looked at.
const AROUND: [(f32, f32); 8] = [(1.0, 0.0), (0.7071, 0.7071), (0.0, 1.0), (-0.7071, 0.7071), (-1.0, 0.0), (-0.7071, -0.7071), (0.0, -1.0), (0.7071, -0.7071)];

/// Altitude of a square of dry land at a coarser level, 0 on the sea. The first pixel is counted on the whole face.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Window {
    pub heights: *const f32,
    pub level: i32,
    pub x0: i32,
    pub y0: i32,
    pub side: i32,
}

impl Window {
    pub const NONE: Self = Self { heights: std::ptr::null(), level: 0, x0: 0, y0: 0, side: 0 };

    /// The windows of a tile, still without heights. Only levels with some eroded relief have one.
    pub fn of_tile(level: u8, tx: u32, ty: u32) -> [Self; WINDOWS] {
        std::array::from_fn(|n| {
            let up = COARSER[n];
            if level < FIRST_LEVEL + up {
                return Self::NONE;
            }
            let span = TILE_TEX_RES as i32 - 1;
            let start = |t: u32| ((t as i32 * span) >> up) - MARGIN;
            Self { heights: std::ptr::null(), level: (level - up).into(), x0: start(tx), y0: start(ty), side: (span >> up) + 3 + 2 * MARGIN }
        })
    }

    /// Bilinear altitude at a position in pixels of the window.
    #[inline]
    unsafe fn at(&self, x: f32, y: f32) -> f32 {
        let most = (self.side - 2) as f32;
        let (x, y) = (x.clamp(0.0, most), y.clamp(0.0, most));
        let (i, j) = (x as usize, y as usize);
        let (fx, fy) = (x - i as f32, y - j as f32);
        let side = self.side as usize;
        let row = self.heights.add(j * side + i);
        let top = *row + (*row.add(1) - *row) * fx;
        let bottom = *row.add(side) + (*row.add(side + 1) - *row.add(side)) * fx;
        top + (bottom - top) * fy
    }
}

/// Relief around a tile.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Heights {
    pub windows: [Window; WINDOWS],
    /// Fields of the levels coarser than those of the windows
    pub fields: *const (Key, *const Field),
    pub count: i32,
}
// Nothing changes behind these pointers while they are read.
unsafe impl Sync for Window {}
unsafe impl Sync for Heights {}

/// Fields that matter to a tile: beyond, shadows are long gone.
pub(crate) fn wanted(face: u8, level: u8, tx: u32, ty: u32, radius_m: f32) -> impl Iterator<Item = Key> {
    let last = Window::of_tile(level, tx, ty).iter().filter(|w| w.side > 0).last().map_or(level, |w| w.level as u8 - 1);
    let mut far = false;
    std::iter::successors(Key::under(face, last, tx >> (level - last), ty >> (level - last)), |k| k.up()).take_while(move |k| {
        let enough = far;
        far = 26.0 * crate::terrain::card::pixel_m(k.level, radius_m) > FAR_M;
        !enough
    })
}

/// Highest of the slopes from a point to those `steps` away.
#[inline]
fn steepest(steps: &[f32], pixel_m: f32, own: f32, at: impl Fn(f32) -> f32) -> f32 {
    let mut most = 0.0f32;
    for &d in steps {
        if d * pixel_m > FAR_M {
            break;
        }
        let up = (at(d) - own) / (d * pixel_m);
        most = if up > most { up } else { most };
    }
    most
}

/// Derivatives of the direction of a point of a face, along both axes of the face.
fn axes(face: u8, dir: Vec3) -> (Vec3, Vec3) {
    let (u, v) = match face {
        0 => (Vec3::new(0.0, 0.0, -1.0), Vec3::Y),
        1 => (Vec3::new(0.0, 0.0, 1.0), Vec3::Y),
        2 => (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0)),
        3 => (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)),
        4 => (Vec3::new(1.0, 0.0, 0.0), Vec3::Y),
        _ => (Vec3::new(-1.0, 0.0, 0.0), Vec3::Y),
    };
    // The largest coordinate of `dir` is one over the length of the point on the cube.
    let inv = dir.x.abs().max(dir.y.abs()).max(dir.z.abs());
    ((u - dir * u.dot(dir)) * inv, (v - dir * v.dot(dir)) * inv)
}

impl Heights {
    /// Steepest rise from a point of the face towards `(x, y)`, a direction in pixels whose length is that of `per`
    /// radians for a whole face. `level` is that of `(px, py)`, `close` the ground of the tile some pixels away.
    #[allow(clippy::too_many_arguments)]
    unsafe fn rise(&self, level: u8, (px, py): (i32, i32), (x, y): (f32, f32), per: f32, radius_m: f32, close: &impl Fn(i32, i32) -> f32, [near, around, further]: [&[f32]; 3]) -> f32 {
        let metres = |level: i32| per * radius_m * 2.0 / ((1u32 << level) as f32 * 255.0);
        let mut most = 0.0f32;
        for d in CLOSE {
            let up = (close((x * d as f32).round() as i32, (y * d as f32).round() as i32) - close(0, 0)) / (d as f32 * metres(level.into()));
            most = if up > most { up } else { most };
        }
        for (n, w) in self.windows.iter().enumerate() {
            if w.side == 0 {
                break;
            }
            let scale = 1.0 / (1u32 << (i32::from(level) - w.level)) as f32;
            // Whole pixels first: single precision is too coarse for those of a face.
            let split = i32::from(level) - w.level;
            let local = |p: i32, first: i32| ((p >> split) - first) as f32 + (p & ((1 << split) - 1)) as f32 * scale;
            let (i, j) = (local(px, w.x0), local(py, w.y0));
            let up = steepest(if n == 0 { near } else { around }, metres(w.level), w.at(i, j), |d| w.at(i + x * d, j + y * d));
            most = if up > most { up } else { most };
        }
        for n in 0..self.count as usize {
            let (key, field) = &*self.fields.add(n);
            let field = &**field;
            let (i, j) = key.place(level, px, py);
            let up = steepest(further, metres(key.level.into()), field.ground_at(i, j), |d| field.ground_at(i + x * d, j + y * d));
            most = if up > most { up } else { most };
        }
        most
    }

    /// Slopes of the drawn ground, height of the ground towards the sun & share of the sky in sight, as bytes.
    /// `slope` is the rise over run along both axes, for pixels as wide as those of a whole level on average.
    pub(crate) unsafe fn light_at(&self, face: u8, level: u8, (px, py): (i32, i32), slope: (f32, f32), radius_m: f32, close: impl Fn(i32, i32) -> f32) -> [u8; BYTES] {
        let dir = pixel_dir(face, level, px, py);
        let (u, v) = axes(face, dir);
        // Way to the sun, in steps along the axes of the face
        let east = Vec3::Y.cross(dir);
        let flat = east.length_sq().sqrt().max(1e-6);
        let east = east * (1.0 / flat);
        let sun = east * SUN.0 + dir.cross(east) * SUN.1;
        let (uu, uv, vv, su, sv) = (u.dot(u), u.dot(v), v.dot(v), sun.dot(u), sun.dot(v));
        let det = uu * vv - uv * uv;
        let (a, b) = ((su * vv - sv * uv) / det, (sv * uu - su * uv) / det);
        let long = (a * a + b * b).sqrt();
        let to_sun = self.rise(level, (px, py), (a / long, b / long), 1.0 / long, radius_m, &close, [&NEAR, &AROUND_IT, &FURTHER]);
        let mut sky = 0.0f32;
        for (x, y) in AROUND {
            let t = self.rise(level, (px, py), (x, y), (u * x + v * y).length_sq().sqrt(), radius_m, &close, [&NEAR_SKY, &AROUND_SKY, &FURTHER_SKY]);
            sky += 0.125 / (1.0 + t * t);
        }
        let flat = 1.0 / (1.0 + slope.0 * slope.0 + slope.1 * slope.1).sqrt();
        // Rounded up or down at random, or the gentlest slopes would show steps.
        let mut h = (px as u32).wrapping_mul(0x9E37_79B1) ^ (py as u32).wrapping_mul(0x85EB_CA6B);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h ^= h >> 12;
        let byte = |v: f32, k: u32| (v * 254.0 + ((h >> (8 * k)) & 255) as f32 * (1.0 / 256.0)) as u8;
        [byte(0.5 + 0.5 * slope.0 * flat, 0), byte(0.5 + 0.5 * slope.1 * flat, 1), byte(to_sun / (to_sun + 0.5), 2), byte(sky, 3)]
    }
}
