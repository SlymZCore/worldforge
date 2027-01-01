//! AVX2 kernels of [`crate::noise::Noise3D`]: eight lattice lookups at a time.
//!
//! `sample_grad` & `wave_sums` match the scalar code to rounding errors; all the others return exactly the same bits.

use crate::math::Vec3;
use crate::noise::PERM_LEN;
use std::arch::x86_64::*;

type Perm = [u8; PERM_LEN];

/// Four consecutive table bytes starting at each index (all below 512; the table is padded).
#[inline(always)]
unsafe fn gather(perm: &Perm, idx: __m256i) -> __m256i {
    _mm256_i32gather_epi32::<1>(perm.as_ptr() as *const i32, idx)
}

#[inline(always)]
unsafe fn low_byte(v: __m256i) -> __m256i {
    _mm256_and_si256(v, _mm256_set1_epi32(255))
}

#[inline(always)]
unsafe fn second_byte(v: __m256i) -> __m256i {
    low_byte(_mm256_srli_epi32::<8>(v))
}

#[inline(always)]
unsafe fn fade(t: __m256) -> __m256 {
    let a = _mm256_sub_ps(_mm256_mul_ps(t, _mm256_set1_ps(6.0)), _mm256_set1_ps(15.0));
    let b = _mm256_add_ps(_mm256_mul_ps(t, a), _mm256_set1_ps(10.0));
    _mm256_mul_ps(_mm256_mul_ps(_mm256_mul_ps(t, t), t), b)
}

#[inline(always)]
unsafe fn lerp(a: __m256, b: __m256, t: __m256) -> __m256 {
    _mm256_add_ps(a, _mm256_mul_ps(_mm256_sub_ps(b, a), t))
}

/// Dot product of `(x, y, z)` with the gradient selected by the low 4 bits of `hash`.
#[inline(always)]
unsafe fn grad(hash: __m256i, x: __m256, y: __m256, z: __m256) -> __m256 {
    let h = _mm256_and_si256(hash, _mm256_set1_epi32(15));
    let below = |n: i32| _mm256_castsi256_ps(_mm256_cmpgt_epi32(_mm256_set1_epi32(n), h));
    let u = _mm256_blendv_ps(y, x, below(8));
    // 12 and 14 are the values whose bits 1101 read 1100.
    let is_x = _mm256_cmpeq_epi32(_mm256_and_si256(h, _mm256_set1_epi32(13)), _mm256_set1_epi32(12));
    let v = _mm256_blendv_ps(z, x, _mm256_castsi256_ps(is_x));
    let v = _mm256_blendv_ps(v, y, below(4));
    let sign_u = _mm256_slli_epi32::<31>(h);
    let sign_v = _mm256_slli_epi32::<30>(_mm256_and_si256(h, _mm256_set1_epi32(2)));
    _mm256_add_ps(
        _mm256_xor_ps(u, _mm256_castsi256_ps(sign_u)),
        _mm256_xor_ps(v, _mm256_castsi256_ps(sign_v)),
    )
}

/// `noise.sample(p * freq[i])` for the eight frequencies.
#[inline]
pub(crate) fn sample8(perm: &Perm, p: Vec3, freq: &[f32; 8]) -> [f32; 8] {
    // SAFETY: this module is only compiled when AVX2 is enabled for the whole build, and every
    // table index is at most 511 with 4 readable bytes behind it.
    #[allow(unused_unsafe)]
    unsafe {
        let freq = _mm256_loadu_ps(freq.as_ptr());
        let along = |c: f32| _mm256_mul_ps(_mm256_set1_ps(c), freq);
        lattice8(perm, along(p.x), along(p.y), along(p.z))
    }
}

/// `noise.sample` at eight points, given as their x, y & z.
#[inline]
pub(crate) fn sample8_at(perm: &Perm, at: &[[f32; 8]; 3]) -> [f32; 8] {
    // SAFETY: as in `sample8`.
    #[allow(unused_unsafe)]
    unsafe {
        let [x, y, z] = [0, 1, 2].map(|d| _mm256_loadu_ps(at[d].as_ptr()));
        lattice8(perm, x, y, z)
    }
}

#[inline(always)]
unsafe fn lattice8(perm: &Perm, x: __m256, y: __m256, z: __m256) -> [f32; 8] {
    let ((x0, xf), (y0, yf), (z0, zf)) = (split(x), split(y), split(z));
    let mut out = [0.0f32; 8];
    _mm256_storeu_ps(out.as_mut_ptr(), blend(hashes(perm, [x0, y0, z0]), [xf, yf, zf]));
    out
}

/// Lattice cell of each lane, modulo 256, and where it is there.
#[inline(always)]
unsafe fn split(v: __m256) -> (__m256i, __m256) {
    let cell = _mm256_floor_ps(v);
    (low_byte(_mm256_cvttps_epi32(cell)), _mm256_sub_ps(v, cell))
}

/// Hashes of the corners of lattice cells: at x & y, x & y + 1, x + 1 & y, then x + 1 & y + 1. That of the upper z is the
/// second byte of each lane.
#[inline(always)]
unsafe fn hashes(perm: &Perm, [x0, y0, z0]: [__m256i; 3]) -> [__m256i; 4] {
    let col = gather(perm, x0);
    let a = gather(perm, _mm256_add_epi32(low_byte(col), y0));
    let b = gather(perm, _mm256_add_epi32(second_byte(col), y0));
    [low_byte(a), second_byte(a), low_byte(b), second_byte(b)].map(|v| gather(perm, _mm256_add_epi32(v, z0)))
}

/// Half the gradients of `grad` along each axis, by the low 4 bits of their hash: 0.5, -0.5 or 0, of which only the last byte
/// is not 0.
const P: i8 = 0x3F;
const M: i8 = 0xBFu8 as i8;
const SLOPES: [[i8; 16]; 3] = [
    [P, M, P, M, P, M, P, M, 0, 0, 0, 0, P, 0, M, 0],
    [P, P, M, M, 0, 0, 0, 0, P, M, P, M, P, M, P, M],
    [0, 0, 0, 0, P, P, M, M, P, P, M, M, 0, P, 0, M],
];

/// Noise at `f` of the lower corner of cells, from the hashes of their corners.
#[inline(always)]
unsafe fn blend([aa, ab, ba, bb]: [__m256i; 4], [xf, yf, zf]: [__m256; 3]) -> __m256 {
    let one = _mm256_set1_ps(1.0);
    let (u, v, w) = (fade(xf), fade(yf), fade(zf));
    let (x1, y1, z1) = (_mm256_sub_ps(xf, one), _mm256_sub_ps(yf, one), _mm256_sub_ps(zf, one));
    let [sx, sy, sz] = SLOPES.each_ref().map(|t| _mm256_broadcastsi128_si256(_mm_loadu_si128(t.as_ptr() as *const __m128i)));
    // Half of `grad`: products with 0, 0.5 & -0.5 are exact, and add up as the two that it picks.
    let half = |hash: __m256i, x: __m256, y: __m256, z: __m256| {
        let slope = |t: __m256i, c: __m256| _mm256_mul_ps(_mm256_castsi256_ps(_mm256_shuffle_epi8(t, hash)), c);
        _mm256_add_ps(_mm256_add_ps(slope(sx, x), slope(sy, y)), slope(sz, z))
    };
    // Along z: the hash goes to the last byte, & the others make zeros.
    let edge = |hashes: __m256i, x: __m256, y: __m256| {
        let (hashes, zeros) = (_mm256_and_si256(hashes, _mm256_set1_epi32(0x0F0F)), _mm256_set1_epi32(0x0080_8080));
        let (low, high) = (_mm256_or_si256(_mm256_slli_epi32::<24>(hashes), zeros), _mm256_or_si256(_mm256_slli_epi32::<16>(hashes), zeros));
        (half(low, x, y, zf), half(high, x, y, z1))
    };
    let ((a0, a1), (b0, b1)) = (edge(aa, xf, yf), edge(ba, x1, yf));
    let ((c0, c1), (d0, d1)) = (edge(ab, xf, y1), edge(bb, x1, y1));
    let (nx00, nx10, nx01, nx11) = (lerp(a0, b0, u), lerp(c0, d0, u), lerp(a1, b1, u), lerp(c1, d1, u));
    let sum = lerp(lerp(nx00, nx10, v), lerp(nx01, nx11, v), w);
    _mm256_add_ps(sum, sum)
}

/// Whether all lanes of two vectors are the same.
#[inline(always)]
unsafe fn same(a: [__m256i; 3], b: [__m256i; 3]) -> bool {
    let [x, y, z] = std::array::from_fn(|d| _mm256_xor_si256(a[d], b[d]));
    let apart = _mm256_or_si256(_mm256_or_si256(x, y), z);
    _mm256_testz_si256(apart, apart) == 1
}

/// Lattice cells of eight points & the hashes of their corners, kept from one call to the next.
#[derive(Clone, Copy)]
pub(crate) struct Cells([__m256i; 3], [__m256i; 4]);

impl Cells {
    pub(crate) fn new() -> Self {
        // SAFETY: as in `sample8`. No cell has this number.
        #[allow(unused_unsafe)]
        unsafe { Self([_mm256_set1_epi32(-1); 3], [_mm256_setzero_si256(); 4]) }
    }

    /// Moves to the cells `at`, looking up only the corners of those that have changed if they are few.
    #[inline(always)]
    unsafe fn follow(&mut self, perm: &Perm, at: [__m256i; 3]) {
        let [x, y, z] = std::array::from_fn(|d| _mm256_cmpeq_epi32(at[d], self.0[d]));
        let same = _mm256_and_si256(_mm256_and_si256(x, y), z);
        let mut left = !_mm256_movemask_ps(_mm256_castsi256_ps(same)) & 255;
        if left == 0 {
            return;
        }
        self.0 = at;
        if left.count_ones() > 3 {
            self.1 = hashes(perm, at);
            return;
        }
        let cells: [[i32; 8]; 3] = std::mem::transmute(at);
        let lanes = _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7);
        while left != 0 {
            let k = left.trailing_zeros();
            left &= left - 1;
            let here = _mm256_cmpeq_epi32(lanes, _mm256_set1_epi32(k as i32));
            for (to, hash) in self.1.iter_mut().zip(corners_of(perm, cells.map(|c| c[k as usize] as usize))) {
                *to = _mm256_blendv_epi8(*to, _mm256_set1_epi32(hash), here);
            }
        }
    }
}

/// `hashes` of a single cell.
#[inline(always)]
fn corners_of(perm: &Perm, [x, y, z]: [usize; 3]) -> [i32; 4] {
    let (a, b) = (perm[x] as usize + y, perm[x + 1] as usize + y);
    [a, a + 1, b, b + 1].map(|k| i32::from(u16::from_le_bytes([perm[perm[k] as usize + z], perm[perm[k] as usize + z + 1]])))
}

/// Sums over `octaves`, each a frequency & a height, of the noise at eight points shifted by each of `apart`. `cells` go
/// from one call to the next, for points that hardly move.
#[inline]
pub(crate) fn sums8(perm: &Perm, p: &[[f32; 8]; 3], apart: &[Vec3; 3], octaves: &[(f32, f32)], cells: &mut [[Cells; 3]]) -> [[f32; 8]; 3] {
    // SAFETY: as in `sample8`; `Cells` are as many `i32`.
    #[allow(unused_unsafe)]
    unsafe {
        let p = p.each_ref().map(|c| _mm256_loadu_ps(c.as_ptr()));
        let at = apart.map(|o| [(p[0], o.x), (p[1], o.y), (p[2], o.z)].map(|(p, o)| _mm256_add_ps(p, _mm256_set1_ps(o))));
        let mut sums = [_mm256_setzero_ps(); 3];
        for (&(freq, high), cells) in octaves.iter().zip(cells) {
            for ((sum, at), cells) in sums.iter_mut().zip(&at).zip(cells) {
                let [(x0, xf), (y0, yf), (z0, zf)] = at.map(|v| split(_mm256_mul_ps(v, _mm256_set1_ps(freq))));
                cells.follow(perm, [x0, y0, z0]);
                *sum = _mm256_add_ps(*sum, _mm256_mul_ps(blend(cells.1, [xf, yf, zf]), _mm256_set1_ps(high)));
            }
        }
        sums.map(|sum| {
            let mut out = [0.0f32; 8];
            _mm256_storeu_ps(out.as_mut_ptr(), sum);
            out
        })
    }
}

/// Noise of `frac` in the lattice cells `cell`, which points next to each other often share.
#[inline(always)]
unsafe fn near8(perm: &Perm, cell: [__m256i; 3], frac: [__m256; 3]) -> [f32; 8] {
    let cell = cell.map(|c| low_byte(c));
    let first = cell.map(|c| _mm256_broadcastd_epi32(_mm256_castsi256_si128(c)));
    let corners = if same(cell, first) {
        corners_of(perm, cell.map(|c| _mm_cvtsi128_si32(_mm256_castsi256_si128(c)) as usize)).map(|hash| _mm256_set1_epi32(hash))
    } else {
        hashes(perm, cell)
    };
    let mut out = [0.0f32; 8];
    _mm256_storeu_ps(out.as_mut_ptr(), blend(corners, frac));
    out
}

/// `noise.sample(p * freq)` at eight points close to each other.
#[inline]
pub(crate) fn sample8_near(perm: &Perm, p: &[[f32; 8]; 3], freq: f32) -> [f32; 8] {
    // SAFETY: as in `sample8`.
    #[allow(unused_unsafe)]
    unsafe {
        let [(x0, xf), (y0, yf), (z0, zf)] = p.each_ref().map(|c| split(_mm256_mul_ps(_mm256_loadu_ps(c.as_ptr()), _mm256_set1_ps(freq))));
        near8(perm, [x0, y0, z0], [xf, yf, zf])
    }
}

/// The same for positions in double precision, as `Noise3D::fbm_fine` looks at each, or if `SHARP` as `sample_sharp`.
#[inline]
pub(crate) fn fine8_near<const SHARP: bool>(perm: &Perm, p: &[[f64; 8]; 3], freq: f64) -> [f32; 8] {
    // SAFETY: as in `sample8`.
    #[allow(unused_unsafe)]
    unsafe {
        let axis = |c: &[f64; 8]| {
            let at = [0, 4].map(|k| _mm256_mul_pd(_mm256_loadu_pd(c.as_ptr().add(k)), _mm256_set1_pd(freq)));
            let narrow = |v: [__m256d; 2]| { let [a, b] = v.map(|v| _mm256_cvtpd_ps(v)); _mm256_set_m128(b, a) };
            if SHARP {
                let cell = at.map(|v| _mm256_floor_pd(v));
                let [a, b] = cell.map(|v| _mm256_cvttpd_epi32(v));
                (_mm256_set_m128i(b, a), narrow([_mm256_sub_pd(at[0], cell[0]), _mm256_sub_pd(at[1], cell[1])]))
            } else {
                // As in `noise::wrap`
                split(narrow(at.map(|v| {
                    let turns = _mm256_floor_pd(_mm256_mul_pd(v, _mm256_set1_pd(1.0 / 256.0)));
                    _mm256_sub_pd(v, _mm256_mul_pd(turns, _mm256_set1_pd(256.0)))
                })))
            }
        };
        let [(x0, xf), (y0, yf), (z0, zf)] = p.each_ref().map(axis);
        near8(perm, [x0, y0, z0], [xf, yf, zf])
    }
}

/// The eight corners of one lattice cell. Bit 0 of a lane is its x, bit 1 its y, bit 2 its z.
struct Corners {
    /// Offsets from each corner to the point.
    rel: [__m256; 3],
    /// Fade weight along each axis, and its derivative.
    w: [__m256; 3],
    dw: [__m256; 3],
    /// Table index of each corner, below 512.
    hash: __m256i,
}

#[inline(always)]
unsafe fn corners(perm: &Perm, p: Vec3) -> Corners {
    let one = _mm256_set1_ps(1.0);
    let bits = [
        _mm256_setr_ps(0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0),
        _mm256_setr_ps(0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0),
        _mm256_setr_ps(0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0),
    ];
    let mut cell = [0usize; 3];
    let mut rel = [_mm256_setzero_ps(); 3];
    let mut w = rel;
    let mut dw = rel;
    for (d, c) in [p.x, p.y, p.z].into_iter().enumerate() {
        let floor = c.floor();
        cell[d] = (floor as i32 & 255) as usize;
        let t = c - floor;
        rel[d] = _mm256_sub_ps(_mm256_set1_ps(t), bits[d]);
        let f = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let df = 30.0 * t * t * (t * (t - 2.0) + 1.0);
        let upper = _mm256_cmp_ps::<_CMP_EQ_OQ>(bits[d], one);
        w[d] = _mm256_blendv_ps(_mm256_set1_ps(1.0 - f), _mm256_set1_ps(f), upper);
        dw[d] = _mm256_blendv_ps(_mm256_set1_ps(-df), _mm256_set1_ps(df), upper);
    }
    let [x0, y0, z0] = cell;
    let (a, b) = (perm[x0] as usize + y0, perm[x0 + 1] as usize + y0);
    let at = |i: usize| (perm[i] as usize + z0) as i32;
    let low = _mm_setr_epi32(at(a), at(b), at(a + 1), at(b + 1));
    let hash = _mm256_set_m128i(_mm_add_epi32(low, _mm_set1_epi32(1)), low);
    Corners { rel, w, dw, hash }
}

#[inline(always)]
unsafe fn sum(v: __m256) -> f32 {
    let q = _mm_add_ps(_mm256_castps256_ps128(v), _mm256_extractf128_ps::<1>(v));
    let d = _mm_add_ps(q, _mm_movehl_ps(q, q));
    _mm_cvtss_f32(_mm_add_ss(d, _mm_shuffle_ps::<1>(d, d)))
}

#[inline(always)]
unsafe fn mul3(a: __m256, b: __m256, c: __m256) -> __m256 {
    _mm256_mul_ps(_mm256_mul_ps(a, b), c)
}

/// See [`crate::noise::Noise3D::sample_grad`].
#[inline]
pub(crate) fn sample_grad(perm: &Perm, p: Vec3) -> (f32, Vec3) {
    // SAFETY: as in `sample8`.
    #[allow(unused_unsafe)]
    unsafe {
        let Corners { rel: [x, y, z], w: [wx, wy, wz], dw: [dx, dy, dz], hash } = corners(perm, p);
        let h = low_byte(gather(perm, hash));
        let (one, zero) = (_mm256_set1_ps(1.0), _mm256_setzero_ps());
        let g = [grad(h, one, zero, zero), grad(h, zero, one, zero), grad(h, zero, zero, one)];
        let n = grad(h, x, y, z);
        let weight = mul3(wx, wy, wz);
        let slope = |g: __m256, d: __m256| sum(_mm256_add_ps(_mm256_mul_ps(g, weight), _mm256_mul_ps(d, n)));
        (
            sum(_mm256_mul_ps(n, weight)),
            Vec3::new(
                slope(g[0], mul3(dx, wy, wz)),
                slope(g[1], mul3(wx, dy, wz)),
                slope(g[2], mul3(wx, wy, dz)),
            ),
        )
    }
}

/// Sine and cosine for moderate angles (a few dozen turns at most), to ~1e-7.
#[inline(always)]
unsafe fn sin_cos(x: __m256) -> (__m256, __m256) {
    let set = |v: f32| _mm256_set1_ps(v);
    let q = _mm256_cvtps_epi32(_mm256_mul_ps(x, set(std::f32::consts::FRAC_2_PI)));
    let k = _mm256_cvtepi32_ps(q);
    // pi / 2 in three parts, so that the reduction stays exact.
    let mut r = x;
    for part in [1.570_312_5f32, 4.837_513e-4, 7.549_79e-8] {
        r = _mm256_sub_ps(r, _mm256_mul_ps(k, set(part)));
    }
    let r2 = _mm256_mul_ps(r, r);
    let poly = |a: f32, b: f32, c: f32| {
        let t = _mm256_add_ps(_mm256_mul_ps(set(a), r2), set(b));
        _mm256_add_ps(_mm256_mul_ps(t, r2), set(c))
    };
    let s = poly(-1.951_529_6e-4, 8.332_161e-3, -1.666_665_5e-1);
    let s = _mm256_add_ps(r, _mm256_mul_ps(_mm256_mul_ps(s, r2), r));
    let c = poly(2.443_315_7e-5, -1.388_731_6e-3, 4.166_664_6e-2);
    let c = _mm256_add_ps(
        _mm256_sub_ps(set(1.0), _mm256_mul_ps(set(0.5), r2)),
        _mm256_mul_ps(_mm256_mul_ps(c, r2), r2),
    );
    let swap = _mm256_castsi256_ps(_mm256_slli_epi32::<31>(q));
    let two = _mm256_set1_epi32(2);
    let sign_s = _mm256_slli_epi32::<30>(_mm256_and_si256(q, two));
    let sign_c = _mm256_slli_epi32::<30>(_mm256_and_si256(_mm256_add_epi32(q, _mm256_set1_epi32(1)), two));
    (
        _mm256_xor_ps(_mm256_blendv_ps(s, c, swap), _mm256_castsi256_ps(sign_s)),
        _mm256_xor_ps(_mm256_blendv_ps(c, s, swap), _mm256_castsi256_ps(sign_c)),
    )
}

/// Weighted sums of the cosines and sines of [`crate::noise::Noise3D::directional_wave`], at the
/// lattice position `q`.
#[inline]
pub(crate) fn wave_sums(perm: &Perm, q: Vec3, side: Vec3, k_phase: f32) -> (f32, f32) {
    // SAFETY: as in `sample8`; jitter indices are masked to 511.
    #[allow(unused_unsafe)]
    unsafe {
        let Corners { rel, w: [wx, wy, wz], hash, .. } = corners(perm, q);
        let mut along = _mm256_setzero_ps();
        for ((rel, shift), side) in rel.into_iter().zip([0, 67, 149]).zip([side.x, side.y, side.z]) {
            let idx = _mm256_and_si256(_mm256_add_epi32(hash, _mm256_set1_epi32(shift)), _mm256_set1_epi32(511));
            let byte = _mm256_cvtepi32_ps(low_byte(gather(perm, idx)));
            let jitter = _mm256_sub_ps(_mm256_mul_ps(byte, _mm256_set1_ps(0.8 / 255.0)), _mm256_set1_ps(0.4));
            along = _mm256_add_ps(along, _mm256_mul_ps(_mm256_sub_ps(rel, jitter), _mm256_set1_ps(side)));
        }
        let (s, c) = sin_cos(_mm256_mul_ps(along, _mm256_set1_ps(k_phase)));
        let weight = mul3(wx, wy, wz);
        (sum(_mm256_mul_ps(c, weight)), sum(_mm256_mul_ps(s, weight)))
    }
}
