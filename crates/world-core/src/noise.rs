use crate::math::Vec3;
#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
use crate::noise_simd as simd;

/// Two periods of the permutation, plus 4 bytes so that SIMD lookups may read past the last entry.
pub(crate) const PERM_LEN: usize = 516;
/// Most octaves evaluated together.
pub const LANES: usize = 8;

/// `x.rem_euclid(256.0)`, to the last bit but without a slow division.
#[inline(always)]
fn wrap(x: f64) -> f32 {
    (x - (x * (1.0 / 256.0)).floor() * 256.0) as f32
}

/// Fast deterministic 3D gradient noise evaluated directly on the sphere (zero polar distortion, zero seam).
/// Uses a L1-cached permutation table and branchless gradient evaluation for maximum throughput.
#[derive(Clone, Copy, Debug)]
pub struct Noise3D {
    perm: [u8; PERM_LEN],
}

impl Noise3D {
    #[inline]
    pub const fn new(seed: u64) -> Self {
        let mut p = [0u8; 256];
        let mut i = 0usize;
        while i < 256 {
            p[i] = i as u8;
            i += 1;
        }
        // Deterministic SplitMix64 Fisher-Yates shuffle
        let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
        let mut j = 255usize;
        while j > 0 {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z = z ^ (z >> 31);
            let k = (z as usize) % (j + 1);
            let tmp = p[j];
            p[j] = p[k];
            p[k] = tmp;
            j -= 1;
        }
        let mut perm = [0u8; PERM_LEN];
        let mut idx = 0usize;
        while idx < PERM_LEN {
            perm[idx] = p[idx & 255];
            idx += 1;
        }
        Self { perm }
    }

    #[inline(always)]
    fn grad(hash: u8, x: f32, y: f32, z: f32) -> f32 {
        // Branchless 12 Perlin edge-midpoint gradients
        let h = hash & 15;
        let u = if h < 8 { x } else { y };
        let v = if h < 4 {
            y
        } else if h == 12 || h == 14 {
            x
        } else {
            z
        };
        let a = if (h & 1) == 0 { u } else { -u };
        let b = if (h & 2) == 0 { v } else { -v };
        a + b
    }

    #[inline(always)]
    fn fade(t: f32) -> f32 {
        t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
    }

    #[inline(always)]
    fn lerp(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t
    }

    /// Single-octave 3D Perlin gradient noise in roughly `[-1, 1]`.
    #[inline(always)]
    pub fn sample(&self, p: Vec3) -> f32 {
        let xi = p.x.floor() as i32;
        let yi = p.y.floor() as i32;
        let zi = p.z.floor() as i32;

        self.sample_cell([xi, yi, zi], [p.x - xi as f32, p.y - yi as f32, p.z - zi as f32])
    }

    /// `sample(p * freq)` to the last digits: the place inside the cell is worked out in double precision, so that
    /// even the slope between two points a meter apart is right.
    #[inline]
    pub fn sample_sharp(&self, p: [f64; 3], freq: f64) -> f32 {
        let at = p.map(|c| c * freq);
        let cell = at.map(f64::floor);
        self.sample_cell(cell.map(|c| c as i32), [0, 1, 2].map(|k| (at[k] - cell[k]) as f32))
    }

    /// `sample(p * freq)` at eight points close to each other, given as their x, y & z.
    #[inline]
    pub fn sample_near(&self, p: &[[f32; LANES]; 3], freq: f32) -> [f32; LANES] {
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        return simd::sample8_near(&self.perm, p, freq);
        #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
        std::array::from_fn(|k| self.sample(Vec3::new(p[0][k], p[1][k], p[2][k]) * freq))
    }

    /// The same for `fbm_fine(p, 1, freq, ..)`.
    #[inline]
    pub fn sample_fine_near(&self, p: &[[f64; LANES]; 3], freq: f64) -> [f32; LANES] {
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        return simd::fine8_near::<false>(&self.perm, p, freq);
        #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
        std::array::from_fn(|k| self.fbm_fine([p[0][k], p[1][k], p[2][k]], 1, freq, 1.0, 1.0))
    }

    /// The same for `sample_sharp`.
    #[inline]
    pub fn sample_sharp_near(&self, p: &[[f64; LANES]; 3], freq: f64) -> [f32; LANES] {
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        return simd::fine8_near::<true>(&self.perm, p, freq);
        #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
        std::array::from_fn(|k| self.sample_sharp([p[0][k], p[1][k], p[2][k]], freq))
    }

    /// Noise at `f` of the lower corner of a cell of the lattice.
    #[inline(always)]
    fn sample_cell(&self, [xi, yi, zi]: [i32; 3], [xf, yf, zf]: [f32; 3]) -> f32 {
        let u = Self::fade(xf);
        let v = Self::fade(yf);
        let w = Self::fade(zf);

        let x0 = (xi & 255) as usize;
        let y0 = (yi & 255) as usize;
        let z0 = (zi & 255) as usize;

        let perm = &self.perm;
        let a = perm[x0] as usize + y0;
        let aa = perm[a] as usize + z0;
        let ab = perm[a + 1] as usize + z0;
        let b = perm[x0 + 1] as usize + y0;
        let ba = perm[b] as usize + z0;
        let bb = perm[b + 1] as usize + z0;

        let n000 = Self::grad(perm[aa], xf, yf, zf);
        let n100 = Self::grad(perm[ba], xf - 1.0, yf, zf);
        let n010 = Self::grad(perm[ab], xf, yf - 1.0, zf);
        let n110 = Self::grad(perm[bb], xf - 1.0, yf - 1.0, zf);
        let n001 = Self::grad(perm[aa + 1], xf, yf, zf - 1.0);
        let n101 = Self::grad(perm[ba + 1], xf - 1.0, yf, zf - 1.0);
        let n011 = Self::grad(perm[ab + 1], xf, yf - 1.0, zf - 1.0);
        let n111 = Self::grad(perm[bb + 1], xf - 1.0, yf - 1.0, zf - 1.0);

        let nx00 = Self::lerp(n000, n100, u);
        let nx10 = Self::lerp(n010, n110, u);
        let nx01 = Self::lerp(n001, n101, u);
        let nx11 = Self::lerp(n011, n111, u);

        let nxy0 = Self::lerp(nx00, nx10, v);
        let nxy1 = Self::lerp(nx01, nx11, v);

        Self::lerp(nxy0, nxy1, w)
    }

    /// `sample(p * freq[i])` for the first `count` frequencies; the other results are arbitrary.
    #[inline]
    pub fn sample_octaves(&self, p: Vec3, freq: &[f32; LANES], count: usize) -> [f32; LANES] {
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        if count > 1 {
            return simd::sample8(&self.perm, p, freq);
        }
        let mut out = [0.0f32; LANES];
        for (out, &f) in out.iter_mut().zip(freq).take(count) {
            *out = self.sample(p * f);
        }
        out
    }

    /// Sum of up to `octaves` octaves below `max_freq`, faded near it: the core of every FBM.
    #[inline]
    fn octave_sum(&self, p: Vec3, octaves: u32, mut freq: f32, mut amp: f32, lacunarity: f32, gain: f32, max_freq: f32) -> f32 {
        let half_max = max_freq * 0.5;
        let mut sum = 0.0f32;
        let mut left = octaves as usize;
        while left > 0 && freq < max_freq {
            let (mut freqs, mut amps, mut count) = ([0.0f32; LANES], [0.0f32; LANES], 0);
            while count < left.min(LANES) && freq < max_freq {
                let w = if freq > half_max { (max_freq - freq) / half_max } else { 1.0 };
                (freqs[count], amps[count]) = (freq, amp * w);
                count += 1;
                freq *= lacunarity;
                amp *= gain;
            }
            let n = self.sample_octaves(p, &freqs, count);
            for k in 0..count {
                sum += n[k] * amps[k];
            }
            left -= count;
        }
        sum
    }

    #[inline(always)]
    #[cfg_attr(all(target_arch = "x86_64", target_feature = "avx2"), allow(dead_code))]
    fn grad_vec(hash: u8) -> Vec3 {
        Vec3::new(
            Self::grad(hash, 1.0, 0.0, 0.0),
            Self::grad(hash, 0.0, 1.0, 0.0),
            Self::grad(hash, 0.0, 0.0, 1.0),
        )
    }

    /// Same noise as [`Self::sample`], with its analytic gradient.
    #[inline]
    pub fn sample_grad(&self, p: Vec3) -> (f32, Vec3) {
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        return simd::sample_grad(&self.perm, p);
        #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
        self.sample_grad_scalar(p)
    }

    #[inline]
    #[cfg_attr(all(target_arch = "x86_64", target_feature = "avx2"), allow(dead_code))]
    fn sample_grad_scalar(&self, p: Vec3) -> (f32, Vec3) {
        let (xi, yi, zi) = (p.x.floor(), p.y.floor(), p.z.floor());
        let f = [p.x - xi, p.y - yi, p.z - zi];
        let w = f.map(Self::fade);
        let dw = f.map(|t| 30.0 * t * t * (t * (t - 2.0) + 1.0));
        let (x0, y0, z0) = (
            (xi as i32 & 255) as usize,
            (yi as i32 & 255) as usize,
            (zi as i32 & 255) as usize,
        );
        let mut value = 0.0f32;
        let mut grad = Vec3::ZERO;
        for corner in 0..8usize {
            let (i, j, k) = (corner & 1, (corner >> 1) & 1, corner >> 2);
            let a = self.perm[x0 + i] as usize + y0 + j;
            // `a` can reach 511 and the next index 511: both stay inside the 512-entry table.
            let hash = self.perm[self.perm[a] as usize + z0 + k];
            let g = Self::grad_vec(hash);
            let n = g.dot(Vec3::new(f[0] - i as f32, f[1] - j as f32, f[2] - k as f32));
            let axis = |c: usize, d: usize| {
                if c == 1 { (w[d], dw[d]) } else { (1.0 - w[d], -dw[d]) }
            };
            let ((wx, dx), (wy, dy), (wz, dz)) = (axis(i, 0), axis(j, 1), axis(k, 2));
            let weight = wx * wy * wz;
            value += n * weight;
            grad = grad + g * weight + Vec3::new(dx * wy * wz, wx * dy * wz, wx * wy * dz) * n;
        }
        (value, grad)
    }

    /// Wave `(cos, sin, strength)` travelling along `side` (unit vector), whose crests merge
    /// and fork organically. `freq` is in cycles per unit of `p`. Flipping `side` leaves the
    /// cosine unchanged and negates the sine. `strength` drops to 0 at the isolated points where
    /// neighbouring waves cancel out and the phase is undefined.
    #[inline]
    pub fn directional_wave(&self, p: Vec3, side: Vec3, freq: f32) -> (f32, f32, f32) {
        // One lattice cell spans ~1.4 wavelengths.
        let q = p * (freq * 0.7);
        let k_phase = std::f32::consts::TAU / 0.7;
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        let (c, s) = simd::wave_sums(&self.perm, q, side, k_phase);
        #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
        let (c, s) = self.wave_sums_scalar(q, side, k_phase);
        let len = (c * c + s * s).sqrt();
        let inv = 1.0 / len.max(1e-6);
        (c * inv, s * inv, (len * 4.0).min(1.0))
    }

    #[inline]
    #[cfg_attr(all(target_arch = "x86_64", target_feature = "avx2"), allow(dead_code))]
    fn wave_sums_scalar(&self, q: Vec3, side: Vec3, k_phase: f32) -> (f32, f32) {
        let (xi, yi, zi) = (q.x.floor(), q.y.floor(), q.z.floor());
        let (fx, fy, fz) = (q.x - xi, q.y - yi, q.z - zi);
        let (wx, wy, wz) = (Self::fade(fx), Self::fade(fy), Self::fade(fz));
        let (x0, y0, z0) = (
            (xi as i32 & 255) as usize,
            (yi as i32 & 255) as usize,
            (zi as i32 & 255) as usize,
        );
        let (mut c, mut s) = (0.0f32, 0.0f32);
        for corner in 0..8usize {
            let (i, j, k) = (corner & 1, (corner >> 1) & 1, corner >> 2);
            let a = self.perm[x0 + i] as usize + y0 + j;
            let hash = self.perm[a] as usize + z0 + k;
            let jitter = |n: usize| self.perm[(hash + n) & 511] as f32 * (0.8 / 255.0) - 0.4;
            let rel = Vec3::new(
                fx - i as f32 - jitter(0),
                fy - j as f32 - jitter(67),
                fz - k as f32 - jitter(149),
            );
            let weight = (if i == 1 { wx } else { 1.0 - wx })
                * (if j == 1 { wy } else { 1.0 - wy })
                * (if k == 1 { wz } else { 1.0 - wz });
            let (sn, cs) = (rel.dot(side) * k_phase).sin_cos();
            c += cs * weight;
            s += sn * weight;
        }
        (c, s)
    }

    /// Standard multi-octave fractional Brownian motion in roughly `[-1, 1]`.
    #[inline]
    pub fn fbm(&self, p: Vec3, octaves: u32, frequency: f32, lacunarity: f32, gain: f32) -> f32 {
        let octaves = octaves.max(1);
        let (mut norm, mut amp) = (0.0f32, 1.0f32);
        for _ in 0..octaves {
            norm += amp;
            amp *= gain;
        }
        self.octave_sum(p, octaves, frequency, 1.0, lacunarity, gain, f32::INFINITY) / norm.max(1e-6)
    }

    /// Band-limited FBM: skips sub-pixel octaves above `max_freq` with smooth Nyquist fade-out
    /// while preserving exact full-octave normalization (zero LoD pop, zero aliasing).
    #[inline]
    pub fn fbm_band(
        &self,
        p: Vec3,
        octaves: u32,
        frequency: f32,
        lacunarity: f32,
        gain: f32,
        max_freq: f32,
    ) -> f32 {
        let oct = octaves.max(1);
        let full_norm = if (1.0 - gain).abs() < 1e-5 {
            oct as f32
        } else {
            (1.0 - gain.powi(oct as i32)) / (1.0 - gain)
        };
        self.octave_sum(p, oct, frequency, 1.0, lacunarity, gain, max_freq) / full_norm.max(1e-6)
    }

    /// `fbm_band(p, octaves, frequency, lacunarity, gain, max_freq)` for several bands at once: same bits,
    /// but octaves of all of them share the calls to the SIMD kernel. 48 octaves in all at most.
    #[inline]
    pub fn fbm_bands<const K: usize>(&self, bands: [(Vec3, u32, f32, f32, f32); K], max_freq: f32) -> [f32; K] {
        const MOST: usize = 48;
        let half_max = max_freq * 0.5;
        let (mut at, mut amps, mut count) = ([[0.0f32; LANES]; 3 * MOST / LANES], [0.0f32; MOST], 0);
        let mut ends = [0usize; K];
        let mut norms = [0.0f32; K];
        for (k, (p, octaves, frequency, lacunarity, gain)) in bands.into_iter().enumerate() {
            norms[k] = if (1.0 - gain).abs() < 1e-5 { octaves as f32 } else { (1.0 - gain.powi(octaves as i32)) / (1.0 - gain) };
            let (mut freq, mut amp) = (frequency, 1.0f32);
            for _ in 0..octaves {
                if freq >= max_freq {
                    break;
                }
                let (block, lane) = (count / LANES, count % LANES);
                for (d, c) in [p.x, p.y, p.z].into_iter().enumerate() {
                    at[3 * block + d][lane] = c * freq;
                }
                amps[count] = amp * if freq > half_max { (max_freq - freq) / half_max } else { 1.0 };
                count += 1;
                freq *= lacunarity;
                amp *= gain;
            }
            ends[k] = count;
        }
        let mut values = [0.0f32; MOST];
        for block in 0..count.div_ceil(LANES) {
            let lanes = [at[3 * block], at[3 * block + 1], at[3 * block + 2]];
            values[block * LANES..][..LANES].copy_from_slice(&self.sample_lanes(&lanes, 0..(count - block * LANES).min(LANES)));
        }
        let mut from = 0;
        std::array::from_fn(|k| {
            let range = from..ends[k];
            from = ends[k];
            values[range.clone()].iter().zip(&amps[range]).fold(0.0f32, |sum, (n, a)| sum + n * a) / norms[k].max(1e-6)
        })
    }

    /// `fbm_band(p + apart[k], octaves, frequency, lacunarity, gain, max_freq)` for three shifts at eight points, given as
    /// their x, y & z: same bits, at less cost when the points hardly move from one call to the next. 8 octaves at most.
    pub fn trio(&self, apart: [Vec3; 3], octaves: u32, frequency: f32, lacunarity: f32, gain: f32, max_freq: f32) -> impl FnMut(&[[f32; LANES]; 3]) -> [[f32; LANES]; 3] + '_ {
        let half_max = max_freq * 0.5;
        let norm = if (1.0 - gain).abs() < 1e-5 { octaves as f32 } else { (1.0 - gain.powi(octaves as i32)) / (1.0 - gain) };
        let (mut all, mut count) = ([(0.0f32, 0.0f32); LANES], 0);
        let (mut freq, mut amp) = (frequency, 1.0f32);
        while count < octaves as usize && freq < max_freq {
            all[count] = (freq, amp * if freq > half_max { (max_freq - freq) / half_max } else { 1.0 });
            count += 1;
            freq *= lacunarity;
            amp *= gain;
        }
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        let mut cells = [[simd::Cells::new(); 3]; LANES];
        move |p| {
            #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
            let sums = simd::sums8(&self.perm, p, &apart, &all[..count], &mut cells);
            #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
            let sums = apart.map(|o| std::array::from_fn(|k| {
                let p = Vec3::new(p[0][k], p[1][k], p[2][k]) + o;
                all[..count].iter().fold(0.0f32, |sum, &(f, a)| sum + self.sample(p * f) * a)
            }));
            sums.map(|sum| sum.map(|sum| sum / norm.max(1e-6)))
        }
    }

    /// Evaluates a sub-range of FBM octaves `[start_oct, end_oct)` normalized by the full `total_octaves`
    /// norm, band-limited by `max_freq`. Enables exact coarse-grid + per-pixel octave splitting!
    #[inline]
    pub fn fbm_split(
        &self,
        p: Vec3,
        total_octaves: u32,
        start_oct: u32,
        end_oct: u32,
        frequency: f32,
        lacunarity: f32,
        gain: f32,
        max_freq: f32,
    ) -> f32 {
        if start_oct >= end_oct {
            return 0.0;
        }
        let oct = total_octaves.max(1);
        let full_norm = if (1.0 - gain).abs() < 1e-5 {
            oct as f32
        } else {
            (1.0 - gain.powi(oct as i32)) / (1.0 - gain)
        };
        let freq = frequency * lacunarity.powi(start_oct as i32);
        let amp = gain.powi(start_oct as i32);
        let octaves = end_oct.min(oct).saturating_sub(start_oct);
        self.octave_sum(p, octaves, freq, amp, lacunarity, gain, max_freq) / full_norm.max(1e-6)
    }

    /// `fbm_fine(p, 1, freq[i], ..)` for the first `count` frequencies; the other results are arbitrary.
    #[inline]
    pub fn sample_fine(&self, p: [f64; 3], freq: &[f32; LANES], count: usize) -> [f32; LANES] {
        let at = p.map(|c| freq.map(|f| wrap(c * f64::from(f))));
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        if count > 1 {
            return simd::sample8_at(&self.perm, &at);
        }
        let mut out = [0.0f32; LANES];
        for (k, out) in out.iter_mut().enumerate().take(count) {
            *out = self.sample(Vec3::new(at[0][k], at[1][k], at[2][k]));
        }
        out
    }

    /// As `fbm_fine(p, 2, ..)` at two points of this noise and at one of `other`, all with the same `gain`.
    /// `at` holds each point & its frequency. Same bits, in a single call to the SIMD kernel per noise.
    #[inline]
    pub fn fbm_fine_pairs(&self, other: &Self, at: [([f64; 3], f64); 3], lacunarity: f64, gain: f32) -> [f32; 3] {
        let mut lanes = [[0.0f32; LANES]; 3];
        for (k, (p, freq)) in at.into_iter().enumerate() {
            for (octave, f) in [freq, freq * lacunarity].into_iter().enumerate() {
                for d in 0..3 {
                    lanes[d][2 * k + octave] = wrap(p[d] * f);
                }
            }
        }
        let (own, others) = (self.sample_lanes(&lanes, 0..4), other.sample_lanes(&lanes, 4..6));
        let norm = 1.0 + gain;
        let sum = |n: &[f32; LANES], k: usize| (n[2 * k] + n[2 * k + 1] * gain) / norm.max(1e-6);
        [sum(&own, 0), sum(&own, 1), sum(&others, 2)]
    }

    /// `sample` at the points of the lanes in `wanted`; the other results are arbitrary.
    #[inline]
    fn sample_lanes(&self, at: &[[f32; LANES]; 3], wanted: std::ops::Range<usize>) -> [f32; LANES] {
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        {
            let _ = wanted;
            simd::sample8_at(&self.perm, at)
        }
        #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
        {
            let mut out = [0.0f32; LANES];
            for k in wanted {
                out[k] = self.sample(Vec3::new(at[0][k], at[1][k], at[2][k]));
            }
            out
        }
    }

    /// FBM of a position in double precision, for details of a few meters on a planet.
    pub fn fbm_fine(&self, p: [f64; 3], octaves: u32, frequency: f64, lacunarity: f64, gain: f32) -> f32 {
        let (mut sum, mut norm, mut amp, mut freq) = (0.0f32, 0.0f32, 1.0f32, frequency);
        for _ in 0..octaves {
            // The lattice repeats every 256 cells: wrapping changes nothing but the precision.
            let [x, y, z] = p.map(|c| wrap(c * freq));
            sum += self.sample(Vec3::new(x, y, z)) * amp;
            norm += amp;
            amp *= gain;
            freq *= lacunarity;
        }
        sum / norm.max(1e-6)
    }

    /// Ridged multifractal noise in `[0, 1]` for sharp mountain chains.
    #[inline]
    pub fn ridged(&self, p: Vec3, octaves: u32, frequency: f32, lacunarity: f32, gain: f32) -> f32 {
        self.ridged_band(p, octaves, frequency, lacunarity, gain, f32::INFINITY)
    }

    /// Band-limited ridged multifractal noise in `[0, 1]`: skips sub-pixel octaves above `max_freq`
    /// with smooth Nyquist roll-off and continuous normalization (zero LoD brightness seam).
    #[inline]
    pub fn ridged_band(
        &self,
        p: Vec3,
        octaves: u32,
        frequency: f32,
        lacunarity: f32,
        gain: f32,
        max_freq: f32,
    ) -> f32 {
        let half_max = max_freq * 0.5;
        let mut sum = 0.0f32;
        let mut amp = 0.5f32;
        let mut weight = 1.0f32;
        let mut norm = 0.0f32;
        let mut freq = frequency;
        let mut first = true;
        let mut left = octaves.max(1) as usize;
        while left > 0 && (first || freq < max_freq) {
            let (mut freqs, mut amps, mut count) = ([0.0f32; LANES], [0.0f32; LANES], 0);
            while count < left.min(LANES) && (first || freq < max_freq) {
                let fade = if !first && freq > half_max { (max_freq - freq) / half_max } else { 1.0 };
                (freqs[count], amps[count]) = (freq, amp * fade);
                count += 1;
                first = false;
                freq *= lacunarity;
                amp *= gain;
            }
            let n = self.sample_octaves(p, &freqs, count);
            for k in 0..count {
                let mut signal = 1.0 - n[k].abs().clamp(0.0, 1.0);
                signal *= signal;
                signal *= weight;
                weight = (signal * 2.0).clamp(0.0, 1.0);
                sum += signal * amps[k];
                norm += amps[k];
            }
            left -= count;
        }
        (sum / norm.max(1e-6)).clamp(0.0, 1.0)
    }

    /// Branching Alpine / Swiss-style eroded multifractal in `[0, 1]`:
    /// Each octave warps the next and weights fine spurs by parent ridge height, producing
    /// dense, hierarchical Alpine spines, branching spurs (contreforts), and deep dendritic valleys
    /// without any periodic fingerprint artifacts.
    #[inline]
    pub fn alpine_eroded_band(
        &self,
        p: Vec3,
        octaves: u32,
        frequency: f32,
        lacunarity: f32,
        gain: f32,
        max_freq: f32,
    ) -> f32 {
        let half_max = max_freq * 0.5;
        let mut sum = 0.0f32;
        let mut amp = 0.5f32;
        let mut weight = 1.0f32;
        let mut norm = 0.0f32;
        let mut freq = frequency;
        let mut q = p;

        for k in 0..octaves.max(1) {
            if k > 0 && freq >= max_freq {
                break;
            }
            let fade = if k > 0 && freq > half_max {
                (max_freq - freq) / half_max
            } else {
                1.0
            };
            let n = self.sample(q * freq);
            let mut signal = 1.0 - n.abs().clamp(0.0, 1.0);
            signal *= signal;
            signal *= weight;
            weight = (0.20 + 0.80 * (signal * 2.1).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let eff_amp = amp * fade;
            sum += signal * eff_amp;
            norm += eff_amp;

            // Subtle recursive domain-warp along rotated axes so child spurs branch organically at 45–70°
            let warp_scale = (0.28 / freq) * fade;
            let shift = match k & 3 {
                0 => Vec3::new(n, -n * 0.7, n * 0.5),
                1 => Vec3::new(-n * 0.5, n, -n * 0.8),
                2 => Vec3::new(n * 0.8, n * 0.4, -n),
                _ => Vec3::new(-n * 0.7, -n * 0.6, n * 0.9),
            };
            q = q + shift * warp_scale;

            freq *= lacunarity;
            amp *= gain;
        }
        (sum / norm.max(1e-6)).clamp(0.0, 1.0)
    }

    /// Domain-warped 3D FBM on the sphere for organic continental coastlines.
    pub fn warped_fbm(&self, p: Vec3, octaves: u32, frequency: f32, warp_strength: f32) -> f32 {
        if warp_strength <= 1e-4 {
            return self.fbm(p, octaves, frequency, 2.05, 0.5);
        }
        let q = Vec3::new(
            self.fbm(p + Vec3::new(5.2, 1.3, 8.1), 3, frequency * 0.75, 2.0, 0.5),
            self.fbm(p + Vec3::new(1.7, 9.2, 3.4), 3, frequency * 0.75, 2.0, 0.5),
            self.fbm(p + Vec3::new(8.3, 2.8, 6.7), 3, frequency * 0.75, 2.0, 0.5),
        );
        self.fbm(p + q * warp_strength, octaves, frequency, 2.05, 0.5)
    }
}

#[cfg(all(test, target_arch = "x86_64", target_feature = "avx2"))]
mod tests {
    use super::*;

    #[test]
    fn fine_noise_matches_the_plain_formula() {
        let noise = Noise3D::new(7);
        for i in 0..20_000 {
            let t = f64::from(i);
            let p = [(t * 0.37).sin(), (t * 0.73).cos(), t * 1.0e-4 - 1.0];
            let freq: [f32; LANES] = std::array::from_fn(|k| 90.0 * 3.7f32.powi(k as i32));
            let fast = noise.sample_fine(p, &freq, LANES);
            for k in 0..LANES {
                let [x, y, z] = p.map(|c| (c * f64::from(freq[k])).rem_euclid(256.0) as f32);
                assert_eq!(fast[k].to_bits(), noise.sample(Vec3::new(x, y, z)).to_bits(), "{k} at {p:?}");
            }
        }
    }

    #[test]
    fn points_together_have_the_noise_of_each_one() {
        let noise = Noise3D::new(11);
        let apart = [Vec3::new(2.3, 9.4, 5.1), Vec3::new(8.7, 3.2, 1.6), Vec3::new(4.9, 6.8, 10.2)];
        let mut trio = noise.trio(apart, 7, 90.0, 2.13, 0.48, 4000.0);
        for i in 0..5_000 {
            // Close to each other, but for some of them
            let t = i as f32 * 0.01;
            let far = |k: usize| if (i / 64 + k) % 11 == 0 { 0.3 } else { 1e-4 * k as f32 };
            let p: [[f32; LANES]; 3] = [0.37f32, 0.73, 0.11].map(|f| std::array::from_fn(|k| (t * f).sin() + far(k)));
            let fine = p.map(|c| c.map(f64::from));
            let sums = trio(&p);
            for freq in [17.0, 455.0, 8354.3] {
                let (near, wrapped, sharp) = (noise.sample_near(&p, freq), noise.sample_fine_near(&fine, f64::from(freq)), noise.sample_sharp_near(&fine, f64::from(freq)));
                for k in 0..LANES {
                    let (one, own) = (Vec3::new(p[0][k], p[1][k], p[2][k]), [fine[0][k], fine[1][k], fine[2][k]]);
                    let plain = [noise.sample(one * freq), noise.fbm_fine(own, 1, f64::from(freq), 1.0, 1.0), noise.sample_sharp(own, f64::from(freq))];
                    assert_eq!([near[k], wrapped[k], sharp[k]].map(f32::to_bits), plain.map(f32::to_bits), "{one:?} at {freq}");
                    let plain = apart.map(|o| noise.fbm_band(one + o, 7, 90.0, 2.13, 0.48, 4000.0));
                    assert_eq!(sums.map(|s| s[k].to_bits()), plain.map(f32::to_bits), "three sums at {one:?}");
                }
            }
        }
    }

    #[test]
    fn simd_noise_matches_the_scalar_code() {
        let noise = Noise3D::new(42);
        for i in 0..20_000 {
            let t = i as f32;
            let p = Vec3::new((t * 0.37).sin() * 40.0, (t * 0.73).cos() * 300.0, t * 0.013 - 130.0);
            let freq: [f32; LANES] = std::array::from_fn(|k| 0.7 * 2.1f32.powi(k as i32));
            let fast = noise.sample_octaves(p, &freq, LANES);
            for k in 0..LANES {
                assert_eq!(fast[k].to_bits(), noise.sample(p * freq[k]).to_bits(), "octave {k} at {p:?}");
            }
            let ((a, ga), (b, gb)) = (noise.sample_grad(p), noise.sample_grad_scalar(p));
            assert!((a - b).abs() < 2e-6 && (ga - gb).length() < 1e-5, "{a} {b} {ga:?} {gb:?}");
            let side = Vec3::new(t.sin(), t.cos(), 0.4).normalize();
            let k = std::f32::consts::TAU / 0.7;
            let ((c, s), (c2, s2)) = (simd::wave_sums(&noise.perm, p, side, k), noise.wave_sums_scalar(p, side, k));
            assert!((c - c2).abs() < 3e-6 && (s - s2).abs() < 3e-6, "{c} {c2} {s} {s2}");
        }
    }
}
