//! Eight numbers worked on together: each one comes out with the bits that `f32` alone would give.

use crate::noise::LANES;
#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
use std::arch::x86_64::*;
use std::ops::{Add, Div, Mul, Sub};

/// What formulas need, for one number or for eight of them.
pub trait Number: Copy + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Div<Output = Self> {
    fn of(v: f32) -> Self;
    fn abs(self) -> Self;
    fn min(self, o: Self) -> Self;
    fn max(self, o: Self) -> Self;
    fn hypot(self, o: Self) -> Self;
    /// `yes` where this is less than `than`, or else `no`
    fn below(self, than: Self, yes: Self, no: Self) -> Self;

    /// `math::smoothstep`
    #[inline(always)]
    fn smoothstep(self, edge0: Self, edge1: Self) -> Self {
        let t = ((self - edge0) / (edge1 - edge0)).max(Self::of(0.0)).min(Self::of(1.0));
        t * t * (Self::of(3.0) - Self::of(2.0) * t)
    }
}

impl Number for f32 {
    #[inline(always)]
    fn of(v: f32) -> Self {
        v
    }
    #[inline(always)]
    fn abs(self) -> Self {
        f32::abs(self)
    }
    #[inline(always)]
    fn min(self, o: Self) -> Self {
        f32::min(self, o)
    }
    #[inline(always)]
    fn max(self, o: Self) -> Self {
        f32::max(self, o)
    }
    #[inline(always)]
    fn hypot(self, o: Self) -> Self {
        f32::hypot(self, o)
    }
    #[inline(always)]
    fn below(self, than: Self, yes: Self, no: Self) -> Self {
        if self < than { yes } else { no }
    }
    #[inline(always)]
    fn smoothstep(self, edge0: Self, edge1: Self) -> Self {
        crate::math::smoothstep(edge0, edge1, self)
    }
}

#[derive(Clone, Copy, Debug)]
#[repr(align(32))]
pub struct Lanes(pub [f32; LANES]);

/// The same operation in each lane: an instruction of the processor, or a formula where it has none.
macro_rules! each {
    ($simd:ident, $($v:expr),+; $one:expr) => {{
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        // SAFETY: AVX2 is enabled for the whole build, and `Lanes` are eight `f32`.
        let out = unsafe { Lanes(std::mem::transmute::<__m256, [f32; LANES]>($simd($(std::mem::transmute::<[f32; LANES], __m256>($v.0)),+))) };
        #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
        let out = Lanes(std::array::from_fn(|k| $one($($v.0[k]),+)));
        out
    }};
}

impl Add for Lanes {
    type Output = Self;
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        each!(_mm256_add_ps, self, o; |a: f32, b: f32| a + b)
    }
}
impl Sub for Lanes {
    type Output = Self;
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        each!(_mm256_sub_ps, self, o; |a: f32, b: f32| a - b)
    }
}
impl Mul for Lanes {
    type Output = Self;
    #[inline(always)]
    fn mul(self, o: Self) -> Self {
        each!(_mm256_mul_ps, self, o; |a: f32, b: f32| a * b)
    }
}
impl Div for Lanes {
    type Output = Self;
    #[inline(always)]
    fn div(self, o: Self) -> Self {
        each!(_mm256_div_ps, self, o; |a: f32, b: f32| a / b)
    }
}

impl Number for Lanes {
    #[inline(always)]
    fn of(v: f32) -> Self {
        Self([v; LANES])
    }
    #[inline(always)]
    fn abs(self) -> Self {
        each!(_mm256_andnot_ps, Self::of(-0.0), self; |_, b: f32| b.abs())
    }
    #[inline(always)]
    fn min(self, o: Self) -> Self {
        each!(_mm256_min_ps, self, o; f32::min)
    }
    #[inline(always)]
    fn max(self, o: Self) -> Self {
        each!(_mm256_max_ps, self, o; f32::max)
    }
    #[inline(always)]
    fn hypot(self, o: Self) -> Self {
        // In double precision, as libraries do
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        // SAFETY: as in `each`
        return unsafe {
            let wide = |v: &[f32; LANES], k: usize| _mm256_cvtps_pd(_mm_loadu_ps(v.as_ptr().add(4 * k)));
            let half = |k: usize| {
                let (a, b) = (wide(&self.0, k), wide(&o.0, k));
                _mm256_cvtpd_ps(_mm256_sqrt_pd(_mm256_add_pd(_mm256_mul_pd(a, a), _mm256_mul_pd(b, b))))
            };
            Self(std::mem::transmute::<__m256, [f32; LANES]>(_mm256_set_m128(half(1), half(0))))
        };
        #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
        Self(std::array::from_fn(|k| self.0[k].hypot(o.0[k])))
    }
    #[inline(always)]
    fn below(self, than: Self, yes: Self, no: Self) -> Self {
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        // SAFETY: as in `each`
        return unsafe {
            let [a, b, yes, no] = [self, than, yes, no].map(|v| std::mem::transmute::<[f32; LANES], __m256>(v.0));
            Self(std::mem::transmute::<__m256, [f32; LANES]>(_mm256_blendv_ps(no, yes, _mm256_cmp_ps::<_CMP_LT_OQ>(a, b))))
        };
        #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
        Self(std::array::from_fn(|k| if self.0[k] < than.0[k] { yes.0[k] } else { no.0[k] }))
    }
}

impl Lanes {
    #[inline(always)]
    pub fn sqrt(self) -> Self {
        each!(_mm256_sqrt_ps, self; |a: f32| a.sqrt())
    }
}
