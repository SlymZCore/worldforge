//! AVX2 kernels of [`crate::noise::Noise3D`]: eight lattice lookups at a time.
//!
//! `sample8` returns exactly the same bits as the scalar code; the two others match it to
//! rounding errors.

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
    #[allow(unused_unsafe)]
    unsafe {
        let one = _mm256_set1_ps(1.0);
        let split = |v: __m256| {
            let cell = _mm256_floor_ps(v);
            (low_byte(_mm256_cvttps_epi32(cell)), _mm256_sub_ps(v, cell))
        };
        let ((x0, xf), (y0, yf), (z0, zf)) = (split(x), split(y), split(z));
        let (u, v, w) = (fade(xf), fade(yf), fade(zf));
        let (x1, y1, z1) = (_mm256_sub_ps(xf, one), _mm256_sub_ps(yf, one), _mm256_sub_ps(zf, one));

        let col = gather(perm, x0);
        let a = gather(perm, _mm256_add_epi32(low_byte(col), y0));
        let b = gather(perm, _mm256_add_epi32(second_byte(col), y0));
        let aa = gather(perm, _mm256_add_epi32(low_byte(a), z0));
        let ab = gather(perm, _mm256_add_epi32(second_byte(a), z0));
        let ba = gather(perm, _mm256_add_epi32(low_byte(b), z0));
        let bb = gather(perm, _mm256_add_epi32(second_byte(b), z0));
        let above = |v: __m256i| _mm256_srli_epi32::<8>(v);

        let nx00 = lerp(grad(aa, xf, yf, zf), grad(ba, x1, yf, zf), u);
        let nx10 = lerp(grad(ab, xf, y1, zf), grad(bb, x1, y1, zf), u);
        let nx01 = lerp(grad(above(aa), xf, yf, z1), grad(above(ba), x1, yf, z1), u);
        let nx11 = lerp(grad(above(ab), xf, y1, z1), grad(above(bb), x1, y1, z1), u);
        let mut out = [0.0f32; 8];
        _mm256_storeu_ps(out.as_mut_ptr(), lerp(lerp(nx00, nx10, v), lerp(nx01, nx11, v), w));
        out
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
