use crate::math::Vec3;

/// Deterministic master seed that derives isolated sub-seeds per pipeline stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorldSeed(pub u64);

impl WorldSeed {
    /// Hashes an arbitrary string (seed phrase or number) via FNV-1a 64-bit.
    pub fn from_str(s: &str) -> Self {
        if let Ok(num) = s.trim().parse::<u64>() {
            return Self(splitmix64(num ^ 0x9E37_79B9_7F4A_7C15));
        }
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in s.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Self(splitmix64(h))
    }

    /// Derives an independent deterministic seed for a named simulation stage.
    pub fn stage(&self, label: &str) -> Rng64 {
        let mut h = self.0 ^ 0xA076_1D64_78BD_642F;
        for b in label.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Rng64::new(splitmix64(h))
    }

    /// Derives a raw `u64` salt for noise generators in a given stage.
    pub fn stage_u64(&self, label: &str) -> u64 {
        self.stage(label).next_u64()
    }
}

/// Fast deterministic PRNG (SplitMix64) for reproducible world generation.
#[derive(Clone, Copy, Debug)]
pub struct Rng64 {
    state: u64,
}

impl Rng64 {
    #[inline]
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        splitmix64(self.state)
    }

    /// Uniform float in `[0, 1)`.
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    /// Uniform float in `[min, max)`.
    #[inline]
    pub fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.next_f32()
    }

    /// Uniformly distributed point on the unit sphere (Marsaglia/Archimedes method).
    #[inline]
    pub fn unit_sphere(&mut self) -> Vec3 {
        let z = self.range_f32(-1.0, 1.0);
        let theta = self.range_f32(0.0, std::f32::consts::TAU);
        let r = (1.0 - z * z).max(0.0).sqrt();
        Vec3::new(r * theta.cos(), z, r * theta.sin())
    }
}

#[inline]
pub fn splitmix64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}
