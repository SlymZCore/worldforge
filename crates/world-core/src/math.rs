use serde::{Deserialize, Serialize};
use std::ops::{Add, Div, Mul, Neg, Sub};

/// Compact 3D vector on/around the unit sphere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0, z: 0.0 };
    pub const Y: Self = Self { x: 0.0, y: 1.0, z: 0.0 };

    #[inline]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline]
    pub fn cross(self, o: Self) -> Self {
        Self {
            x: self.y * o.z - self.z * o.y,
            y: self.z * o.x - self.x * o.z,
            z: self.x * o.y - self.y * o.x,
        }
    }

    #[inline]
    pub fn length_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline]
    pub fn length(self) -> f32 {
        self.length_sq().sqrt()
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let len = self.length();
        if len > 1e-12 {
            self / len
        } else {
            Self::Y
        }
    }

    /// Converts a unit vector (Y-up = North Pole) to (lat_rad, lon_rad).
    /// lat in [-PI/2, PI/2], lon in [-PI, PI].
    #[inline]
    pub fn to_lat_lon(self) -> (f32, f32) {
        let lat = self.y.clamp(-1.0, 1.0).asin();
        let lon = self.z.atan2(self.x);
        (lat, lon)
    }

    /// Converts (lat_rad, lon_rad) to a unit vector (Y-up = North Pole).
    #[inline]
    pub fn from_lat_lon(lat: f32, lon: f32) -> Self {
        let (slat, clat) = lat.sin_cos();
        let (slon, clon) = lon.sin_cos();
        Self {
            x: clat * clon,
            y: slat,
            z: clat * slon,
        }
    }

    /// Local tangent basis `(east, north)` at a point on the unit sphere.
    #[inline]
    pub fn tangent_basis(self) -> (Self, Self) {
        let mut east = Self::new(-self.z, 0.0, self.x);
        if east.length_sq() < 1e-8 {
            east = Self::new(1.0, 0.0, 0.0);
        } else {
            east = east.normalize();
        }
        let north = east.cross(self).normalize();
        (east, north)
    }

    /// Rodrigues rotation of `self` around unit vector `axis` by `angle_rad`.
    #[inline]
    pub fn rotate_around(self, axis: Self, angle_rad: f32) -> Self {
        let (s, c) = angle_rad.sin_cos();
        self * c + axis.cross(self) * s + axis * (axis.dot(self) * (1.0 - c))
    }
}

impl Add for Vec3 {
    type Output = Self;
    #[inline]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for Vec3 {
    type Output = Self;
    #[inline]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Neg for Vec3 {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

impl Mul<f32> for Vec3 {
    type Output = Self;
    #[inline]
    fn mul(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
}

impl Div<f32> for Vec3 {
    type Output = Self;
    #[inline]
    fn div(self, s: f32) -> Self {
        let inv = 1.0 / s;
        Self::new(self.x * inv, self.y * inv, self.z * inv)
    }
}

#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
