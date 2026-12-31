//! Map drawn by hand that a world must follow: one color per kind of ground, on a flat map of the whole planet.

use crate::math::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// What a color of the sketch asks for. The letters are those of `static/sketch.js`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Zone {
    Sea = b'w',
    Land = b'l',
    Mountains = b'm',
    /// Arcs of volcanic islands facing the ocean, larger ones behind, and crowds of islets.
    Islands = b'a',
    Trench = b't',
}

impl Zone {
    fn from_letter(letter: u8) -> Option<Self> {
        [Self::Sea, Self::Land, Self::Mountains, Self::Islands, Self::Trench].into_iter().find(|&z| z as u8 == letter)
    }
}

/// Equirectangular map, from the north pole down. As on the globe seen from outside, longitudes decrease to the right.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(try_from = "Text", into = "Text")]
pub struct Sketch {
    width: usize,
    height: usize,
    zones: Arc<[Zone]>,
    /// From 0, the drawing is followed closely, to 1, it is only an outline.
    pub freedom: f32,
}

/// The sketch as it travels: letter of each run of equal zones, followed by its length ("w5120l34m3").
#[derive(Clone, Serialize, Deserialize)]
struct Text {
    width: usize,
    height: usize,
    freedom: f32,
    runs: String,
}

/// Column of a longitude on a flat map as seen from outside, in `[0, 1)` from the left.
#[inline]
pub fn column(lon: f32) -> f32 {
    (0.5 - lon / TAU).rem_euclid(1.0)
}

impl Sketch {
    /// Width of the drawings of `static/sketch.js`. Older ones are 1024 wide.
    const MAX_WIDTH: usize = 4096;

    /// Draws a sketch by asking the zone in each direction.
    pub fn draw(width: usize, height: usize, freedom: f32, zone: impl Fn(Vec3) -> Zone) -> Self {
        let zones = (0..width * height)
            .map(|k| {
                let (x, y) = ((k % width) as f32 + 0.5, (k / width) as f32 + 0.5);
                zone(Vec3::from_lat_lon(FRAC_PI_2 - PI * y / height as f32, TAU * (0.5 - x / width as f32)))
            })
            .collect();
        Self { width, height, zones, freedom }
    }

    pub fn zone_at(&self, dir: Vec3) -> Zone {
        let (lat, lon) = dir.to_lat_lon();
        let x = ((column(lon) * self.width as f32) as usize).min(self.width - 1);
        let y = (((0.5 - lat / PI) * self.height as f32) as usize).min(self.height - 1);
        self.zones[y * self.width + x]
    }

    /// Nothing but sea: there is no world to make of it.
    pub fn is_blank(&self) -> bool {
        self.zones.iter().all(|&z| matches!(z, Zone::Sea | Zone::Trench))
    }
}

impl Hash for Sketch {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.width, &self.zones, self.freedom.to_bits()).hash(state);
    }
}

impl From<Sketch> for Text {
    fn from(s: Sketch) -> Self {
        let mut runs = String::new();
        for run in s.zones.chunk_by(|a, b| a == b) {
            runs.push(run[0] as u8 as char);
            runs.push_str(&run.len().to_string());
        }
        Self { width: s.width, height: s.height, freedom: s.freedom, runs }
    }
}

impl TryFrom<Text> for Sketch {
    type Error = String;

    fn try_from(text: Text) -> Result<Self, String> {
        let Text { width, height, freedom, runs } = text;
        if width < 2 || width > Self::MAX_WIDTH || height * 2 != width {
            return Err(format!("croquis de {width} x {height}"));
        }
        let mut zones = Vec::with_capacity(width * height);
        let mut rest = runs.as_str();
        while let Some(letter) = rest.bytes().next() {
            let zone = Zone::from_letter(letter).ok_or("couleur inconnue dans le croquis")?;
            let digits = rest[1..].bytes().take_while(u8::is_ascii_digit).count();
            let count: usize = rest[1..1 + digits].parse().map_err(|_| "croquis illisible")?;
            if count > width * height - zones.len() {
                return Err("croquis trop long".into());
            }
            zones.resize(zones.len() + count, zone);
            rest = &rest[1 + digits..];
        }
        if zones.len() != width * height {
            return Err("croquis incomplet".into());
        }
        Ok(Self { width, height, zones: zones.into(), freedom: if freedom.is_finite() { freedom.clamp(0.0, 1.0) } else { 0.0 } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sketch_survives_its_journey() {
        let zone = |p: Vec3| match (p.y > 0.3, p.x > 0.0, p.z > 0.5) {
            (true, true, _) => Zone::Land,
            (true, ..) => Zone::Mountains,
            (.., true) => Zone::Islands,
            (_, true, _) => Zone::Trench,
            _ => Zone::Sea,
        };
        let sketch = Sketch::draw(256, 128, 0.4, zone);
        let json = serde_json::to_string(&sketch).unwrap();
        let back: Sketch = serde_json::from_str(&json).unwrap();
        assert_eq!(back.zones, sketch.zones);
        for k in 0..2000 {
            let p = Vec3::from_lat_lon((k as f32 * 0.37).sin() * 1.5, k as f32 * 0.61 % TAU - PI);
            if (p.y - 0.3).abs() > 0.03 && p.x.abs() > 0.03 && (p.z - 0.5).abs() > 0.03 {
                assert_eq!(sketch.zone_at(p), zone(p), "{p:?}");
            }
        }
        // The point on the right of the globe seen from outside is on the right of the map.
        assert!(column(-0.5) > column(0.0) && column(0.0) > column(0.5));
    }

    #[test]
    fn drawings_of_the_page_are_read_at_any_of_its_sizes() {
        for width in [1024, 4096] {
            let sea = width * width / 2 - 34;
            let json = serde_json::json!({ "width": width, "height": width / 2, "freedom": 0.2, "runs": format!("w{sea}l34") }).to_string();
            let sketch: Sketch = serde_json::from_str(&json).unwrap();
            // The runs of the server are those of the page: it knows a world it has drawn by their text.
            assert_eq!(serde_json::to_value(&sketch).unwrap()["runs"], format!("w{sea}l34"));
            assert!(!sketch.is_blank());
        }
    }

    #[test]
    fn damaged_sketches_are_refused() {
        for (width, height, runs) in [(4, 2, "w7"), (4, 2, "w9"), (4, 2, "z8"), (4, 2, "w"), (4, 2, "w8é"), (4, 3, "w12"), (4, 2, "w99999999999999999999"), (0, 0, ""), (8192, 4096, "w33554432"), (1 << 20, 1 << 19, "w1")] {
            let json = serde_json::json!({ "width": width, "height": height, "freedom": 0.2, "runs": runs }).to_string();
            assert!(serde_json::from_str::<Sketch>(&json).is_err(), "{json}");
        }
    }
}
