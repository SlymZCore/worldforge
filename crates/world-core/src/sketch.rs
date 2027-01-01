//! Map drawn by hand that a world must follow: one color per kind of ground, on a flat map of the whole planet.

use crate::math::Vec3;
use crate::surface::Biome;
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
    /// Biome painted on each pixel: 0 where the climate decides, or its place in `Biome::PAINTED`, from 1 on.
    biomes: Option<Arc<[u8]>>,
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
    /// The same for biomes, if any is painted: `_` for none, then letters from `A` on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    biomes: Option<String>,
}

/// Column of a longitude on a flat map as seen from outside, in `[0, 1)` from the left.
#[inline]
pub fn column(lon: f32) -> f32 {
    let x = 0.5 - lon / TAU;
    // The remainder takes long, and seldom changes anything.
    if (0.0..1.0).contains(&x) { x } else { x.rem_euclid(1.0) }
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
        Self { width, height, zones, biomes: None, freedom }
    }

    /// The same with the biomes that `biome` gives in each direction.
    pub fn painted(mut self, biome: impl Fn(Vec3) -> Option<Biome>) -> Self {
        let place = |b: Biome| Biome::PAINTED.iter().position(|&o| o == b).map_or(0, |k| k as u8 + 1);
        let of = |k: usize| {
            let (x, y) = ((k % self.width) as f32 + 0.5, (k / self.width) as f32 + 0.5);
            biome(Vec3::from_lat_lon(FRAC_PI_2 - PI * y / self.height as f32, TAU * (0.5 - x / self.width as f32))).map_or(0, place)
        };
        self.biomes = Some((0..self.zones.len()).map(of).collect());
        self
    }

    /// Biomes painted, whose hash is not that of the sketch: the relief does not depend on them.
    pub fn biomes(&self) -> Option<&[u8]> {
        self.biomes.as_deref()
    }

    /// Place of a painted biome in `Biome::PAINTED`, from 1 on, or 0.
    pub fn biome_at(&self, dir: Vec3) -> usize {
        self.biomes.as_ref().map_or(0, |b| usize::from(b[self.pixel(dir)]))
    }

    pub fn zone_at(&self, dir: Vec3) -> Zone {
        self.zones[self.pixel(dir)]
    }

    /// Zone of all that lies within `reach` (radians) of a point, if it is the same everywhere.
    pub fn zone_around(&self, dir: Vec3, reach: f32) -> Option<Zone> {
        let (lat, lon) = dir.to_lat_lon();
        let (width, height) = (self.width as f32, self.height as f32);
        // A pixel more on each side, whatever rounding does
        let row = |lat: f32| ((0.5 - lat / PI) * height).clamp(0.0, height - 1.0);
        let rows = (row(lat + reach) - 1.0).max(0.0) as usize..=((row(lat - reach) + 1.0) as usize).min(self.height - 1);
        // Meridians come together towards the poles.
        let wide = reach.sin() / lat.cos().max(1e-6);
        let across = if lat.abs() + reach < 1.57 && wide < 1.0 { wide.asin() / TAU * width + 2.0 } else { width };
        let (first, count) = ((column(lon) * width - across).rem_euclid(width) as usize, ((2.0 * across) as usize + 1).min(self.width));
        let zone = self.zone_at(dir);
        let mut all = rows.flat_map(|y| (first..first + count).map(move |x| y * self.width + x % self.width));
        all.all(|k| self.zones[k] == zone).then_some(zone)
    }

    fn pixel(&self, dir: Vec3) -> usize {
        let (lat, lon) = dir.to_lat_lon();
        let x = ((column(lon) * self.width as f32) as usize).min(self.width - 1);
        let y = (((0.5 - lat / PI) * self.height as f32) as usize).min(self.height - 1);
        y * self.width + x
    }

    /// Nothing but sea: there is no world to make of it.
    pub fn is_blank(&self) -> bool {
        self.zones.iter().all(|&z| matches!(z, Zone::Sea | Zone::Trench))
    }
}

/// Without its biomes, see [`Sketch::biomes`].
impl Hash for Sketch {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.width, &self.zones, self.freedom.to_bits()).hash(state);
    }
}

/// Letter of each run of equal values, followed by its length.
fn write_runs(letters: impl Iterator<Item = u8>) -> String {
    let (mut runs, mut last) = (String::new(), (0u8, 0usize));
    for letter in letters.map(Some).chain([None]) {
        if letter == Some(last.0) {
            last.1 += 1;
            continue;
        }
        if last.1 > 0 {
            runs.push(last.0 as char);
            runs.push_str(&last.1.to_string());
        }
        last = (letter.unwrap_or(0), 1);
    }
    runs
}

/// The `count` values that such a text stands for.
fn read_runs<T: Clone>(runs: &str, count: usize, value: impl Fn(u8) -> Option<T>) -> Result<Vec<T>, String> {
    let mut out = Vec::with_capacity(count);
    let mut rest = runs;
    while let Some(letter) = rest.bytes().next() {
        let v = value(letter).ok_or("couleur inconnue dans le croquis")?;
        let digits = rest[1..].bytes().take_while(u8::is_ascii_digit).count();
        let run: usize = rest[1..1 + digits].parse().map_err(|_| "croquis illisible")?;
        if run > count - out.len() {
            return Err("croquis trop long".into());
        }
        out.resize(out.len() + run, v);
        rest = &rest[1 + digits..];
    }
    if out.len() != count { Err("croquis incomplet".into()) } else { Ok(out) }
}

const NO_BIOME: u8 = b'_';

impl From<Sketch> for Text {
    fn from(s: Sketch) -> Self {
        Self {
            width: s.width,
            height: s.height,
            freedom: s.freedom,
            runs: write_runs(s.zones.iter().map(|&z| z as u8)),
            biomes: s.biomes.map(|all| write_runs(all.iter().map(|&b| if b == 0 { NO_BIOME } else { b'A' + b - 1 }))),
        }
    }
}

impl TryFrom<Text> for Sketch {
    type Error = String;

    fn try_from(text: Text) -> Result<Self, String> {
        let Text { width, height, freedom, runs, biomes } = text;
        if width < 2 || width > Self::MAX_WIDTH || height * 2 != width {
            return Err(format!("croquis de {width} x {height}"));
        }
        let zones = read_runs(&runs, width * height, Zone::from_letter)?;
        let place = |letter: u8| match letter {
            NO_BIOME => Some(0),
            _ => letter.checked_sub(b'A').filter(|&k| usize::from(k) < Biome::PAINTED.len()).map(|k| k + 1),
        };
        let biomes = biomes.map(|runs| read_runs(&runs, width * height, place)).transpose()?;
        let biomes = biomes.filter(|all| all.iter().any(|&b| b != 0)).map(Arc::from);
        Ok(Self { width, height, zones: zones.into(), biomes, freedom: if freedom.is_finite() { freedom.clamp(0.0, 1.0) } else { 0.0 } })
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
    fn what_lies_around_a_point_is_seen_whole() {
        let sketch = Sketch::draw(512, 256, 0.0, |p| if (p.x * 5.0).sin() + (p.y * 4.0).cos() + (p.z * 6.0).sin() > 0.9 { Zone::Land } else { Zone::Sea });
        let mut found = [0; 2];
        for k in 0..4000 {
            let p = Vec3::from_lat_lon(FRAC_PI_2 * (k as f32 * 0.37).sin(), k as f32 * 0.61 % TAU - PI);
            let reach = [0.01, 0.06, 0.3][k % 3];
            let seen = sketch.zone_around(p, reach);
            found[seen.is_some() as usize] += 1;
            let (east, north) = p.tangent_basis();
            for turn in (0..48).map(|t| t as f32 * TAU / 48.0) {
                let q = p * reach.cos() + (east * turn.cos() + north * turn.sin()) * reach.sin();
                assert!(seen.is_none_or(|zone| zone == sketch.zone_at(q.normalize())), "{p:?}");
            }
        }
        assert!(found.iter().all(|&n| n > 500), "{found:?}");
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

    #[test]
    fn biomes_travel_with_the_sketch_and_old_sketches_have_none() {
        let sketch = Sketch::draw(64, 32, 0.4, |p| if p.y > 0.0 { Zone::Land } else { Zone::Sea });
        assert!(!serde_json::to_string(&sketch).unwrap().contains("biomes"));
        let biome = |p: Vec3| (p.y > 0.3).then_some(if p.x > 0.0 { Biome::Savanna } else { Biome::PolarIce });
        let painted = sketch.clone().painted(biome);
        let json = serde_json::to_string(&painted).unwrap();
        let back: Sketch = serde_json::from_str(&json).unwrap();
        assert!(back.biomes == painted.biomes && back.zones == sketch.zones);
        let at = |p: Vec3| back.biome_at(p.normalize()).checked_sub(1).map(|k| Biome::PAINTED[k]);
        assert_eq!([at(Vec3::new(0.7, 0.7, 0.1)), at(Vec3::new(-0.7, 0.7, 0.1)), at(Vec3::new(0.7, -0.7, 0.1))], [Some(Biome::Savanna), Some(Biome::PolarIce), None]);
        let hash = |s: &Sketch| { let mut h = std::collections::hash_map::DefaultHasher::new(); s.hash(&mut h); h.finish() };
        assert_eq!(hash(&back), hash(&sketch));
        // Damaged, or with nothing painted
        let read = |biomes: &str| serde_json::from_value::<Sketch>(serde_json::json!({ "width": 4, "height": 2, "freedom": 0.2, "runs": "l8", "biomes": biomes }));
        assert!(read("_8").unwrap().biomes.is_none() && read("_7L1").unwrap().biomes.is_some());
        for bad in ["_7", "_9", "M8", "a8", "_", "", "_8é"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
