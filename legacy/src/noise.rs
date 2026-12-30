//! Seeded PRNG (SplitMix64 / Mulberry) and Fast 2D Simplex, FBM & Ridged Multifractal Noise in Pure Rust

#[derive(Clone)]
pub struct SeededRng {
    state: u64,
}

impl SeededRng {
    pub fn from_str(seed: &str) -> Self {
        // FNV-1a 64-bit hash + SplitMix64 warmup
        let mut h: u64 = 0xcbf29ce484222325;
        for b in seed.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        let mut rng = Self { state: h | 1 };
        let _ = rng.next_u64();
        rng
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / 16777216.0)
    }

    #[inline]
    pub fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        min + self.next_f32() * (max - min)
    }

    #[inline]
    pub fn next_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }
}

#[derive(Clone)]
pub struct Simplex2D {
    perm: [u8; 512],
    perm_mod12: [u8; 512],
}

const GRAD2: [[f32; 2]; 12] = [
    [1.0, 1.0],
    [-1.0, 1.0],
    [1.0, -1.0],
    [-1.0, -1.0],
    [1.0, 0.0],
    [-1.0, 0.0],
    [1.0, 0.0],
    [-1.0, 0.0],
    [0.0, 1.0],
    [0.0, -1.0],
    [0.0, 1.0],
    [0.0, -1.0],
];

impl Simplex2D {
    pub fn new(seed: &str) -> Self {
        let mut rng = SeededRng::from_str(seed);
        let mut p = [0u8; 256];
        for (i, val) in p.iter_mut().enumerate() {
            *val = i as u8;
        }
        for i in (1..256).rev() {
            let j = rng.next_usize(i + 1);
            p.swap(i, j);
        }
        let mut perm = [0u8; 512];
        let mut perm_mod12 = [0u8; 512];
        for i in 0..512 {
            perm[i] = p[i & 255];
            perm_mod12[i] = perm[i] % 12;
        }
        Self { perm, perm_mod12 }
    }

    #[inline]
    pub fn noise(&self, xin: f32, yin: f32) -> f32 {
        const F2: f32 = 0.36602542; // 0.5 * (sqrt(3) - 1)
        const G2: f32 = 0.21132487; // (3 - sqrt(3)) / 6

        let s = (xin + yin) * F2;
        let i = (xin + s).floor();
        let j = (yin + s).floor();
        let t = (i + j) * G2;
        let x0 = xin - (i - t);
        let y0 = yin - (j - t);

        let (i1, j1) = if x0 > y0 { (1usize, 0usize) } else { (0usize, 1usize) };

        let x1 = x0 - i1 as f32 + G2;
        let y1 = y0 - j1 as f32 + G2;
        let x2 = x0 - 1.0 + 2.0 * G2;
        let y2 = y0 - 1.0 + 2.0 * G2;

        let ii = (i as i32 & 255) as usize;
        let jj = (j as i32 & 255) as usize;

        let gi0 = self.perm_mod12[ii + self.perm[jj] as usize] as usize;
        let gi1 = self.perm_mod12[ii + i1 + self.perm[jj + j1] as usize] as usize;
        let gi2 = self.perm_mod12[ii + 1 + self.perm[jj + 1] as usize] as usize;

        let mut n0 = 0.0;
        let mut t0 = 0.5 - x0 * x0 - y0 * y0;
        if t0 >= 0.0 {
            t0 *= t0;
            n0 = t0 * t0 * (GRAD2[gi0][0] * x0 + GRAD2[gi0][1] * y0);
        }

        let mut n1 = 0.0;
        let mut t1 = 0.5 - x1 * x1 - y1 * y1;
        if t1 >= 0.0 {
            t1 *= t1;
            n1 = t1 * t1 * (GRAD2[gi1][0] * x1 + GRAD2[gi1][1] * y1);
        }

        let mut n2 = 0.0;
        let mut t2 = 0.5 - x2 * x2 - y2 * y2;
        if t2 >= 0.0 {
            t2 *= t2;
            n2 = t2 * t2 * (GRAD2[gi2][0] * x2 + GRAD2[gi2][1] * y2);
        }

        70.0 * (n0 + n1 + n2)
    }

    #[inline]
    pub fn fbm(&self, x: f32, y: f32, octaves: u32, persistence: f32, lacunarity: f32) -> f32 {
        let mut total = 0.0;
        let mut freq = 1.0;
        let mut amp = 1.0;
        let mut max_val = 0.0;
        for _ in 0..octaves {
            total += self.noise(x * freq, y * freq) * amp;
            max_val += amp;
            amp *= persistence;
            freq *= lacunarity;
        }
        if max_val > 0.0 {
            total / max_val
        } else {
            0.0
        }
    }

    #[inline]
    pub fn ridged(&self, x: f32, y: f32, octaves: u32, persistence: f32, lacunarity: f32) -> f32 {
        let mut total = 0.0;
        let mut freq = 1.0;
        let mut amp = 1.0;
        let mut weight = 1.0;
        let mut max_val = 0.0;
        for _ in 0..octaves {
            let mut signal = 1.0 - self.noise(x * freq, y * freq).abs();
            signal *= signal;
            signal *= weight;
            weight = (signal * 2.0).clamp(0.0, 1.0);
            total += signal * amp;
            max_val += amp;
            amp *= persistence;
            freq *= lacunarity;
        }
        if max_val > 0.0 {
            total / max_val
        } else {
            0.0
        }
    }
}
