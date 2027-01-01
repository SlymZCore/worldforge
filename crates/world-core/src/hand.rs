//! What the user changes by hand on a finished world, with the brush of `static/brush.js`: heights, roughness, lakes,
//! biomes, plants, stones, snow & sand. Only rivers & lakes follow these changes; nothing else of the simulation knows of them.
//!
//! Strokes are kept as they were painted, never as a picture: they stay sharp at any zoom, take no room in a save, and
//! the last one can be undone.

use crate::math::{lerp, smoothstep, Vec3};
use crate::noise::Noise3D;
use crate::rng::WorldSeed;
use crate::surface::Biome;
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    /// Raises the ground by `amount` meters, or lowers it.
    Raise,
    Smooth,
    Rough,
    /// For these, `amount` goes from -1, none left, to 1, as much as there can be.
    Trees,
    Grass,
    Rocks,
    Snow,
    Sand,
    Lake,
    /// Towards the climate of `Stroke::biome`, or back to that of the place below 0.
    Biome,
}

/// One stroke of the brush. It acts once along its path, however often it passes over itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub tool: Tool,
    pub radius_km: f32,
    /// Share of the radius that gets the full effect, which then fades out up to the radius.
    pub hardness: f32,
    pub amount: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biome: Option<Biome>,
    /// Latitudes & longitudes (degrees).
    pub path: Vec<[f64; 2]>,
}

impl Stroke {
    const MOST_POINTS: usize = 1000;

    /// The stroke within the limits of the brush, unless nothing can be made of it.
    pub fn clamped(mut self) -> Option<Self> {
        self.path.truncate(Self::MOST_POINTS);
        let numbers = [self.radius_km, self.hardness, self.amount];
        if self.path.is_empty() || !numbers.iter().all(|v| v.is_finite()) || !self.path.iter().flatten().all(|v| v.abs() <= 360.0) {
            return None;
        }
        if self.tool == Tool::Biome && !self.biome.is_some_and(|b| Biome::PAINTED.contains(&b)) {
            return None;
        }
        self.radius_km = self.radius_km.clamp(0.2, 5000.0);
        self.hardness = self.hardness.clamp(0.0, 1.0);
        self.amount = match self.tool {
            Tool::Raise => self.amount.clamp(-6000.0, 6000.0),
            Tool::Smooth | Tool::Rough => self.amount.clamp(0.0, 1.0),
            _ => self.amount.clamp(-1.0, 1.0),
        };
        Some(self)
    }

    /// Whether rivers & lakes must be worked out again after it.
    pub fn moves_water(&self) -> bool {
        matches!(self.tool, Tool::Raise | Tool::Smooth | Tool::Rough | Tool::Lake)
    }
}

impl Hash for Stroke {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.tool, self.biome).hash(state);
        for v in [self.radius_km, self.hardness, self.amount] {
            v.to_bits().hash(state);
        }
        for v in self.path.iter().flatten() {
            v.to_bits().hash(state);
        }
    }
}

/// All that was changed at one point.
#[derive(Clone, Copy, Debug, Default)]
pub struct Touch {
    /// Height added to the ground (m).
    pub lift_m: f32,
    /// How much of it was dug, even in ground raised before (m).
    pub dug_m: f32,
    /// How much of its own relief the ground has lost, and how rough it was made, in `[0, 1]`.
    pub smooth: f32,
    pub rough: f32,
    /// Height of the hills & mountains made here (m): wide plateaus count for less.
    pub hilly_m: f32,
    /// From -1, none left, to 1, as much as there can be.
    pub trees: f32,
    pub grass: f32,
    pub rocks: f32,
    pub snow: f32,
    pub sand: f32,
    /// Lakes; `Ponds` knows their level.
    pub lake: f32,
    /// Biome painted here, its share in `[0, 1]`, and the climate it brings.
    pub biome: Option<Biome>,
    pub settled: f32,
    pub temp_c: f32,
    pub moisture: f32,
}

impl Touch {
    /// How mountainous the ground is once changed by hand, in `[0, 1]`: `natural` tells how much it would be with hills
    /// of a given height (m).
    #[inline]
    pub fn rugged(&self, natural: impl FnOnce(f32) -> f32) -> f32 {
        lerp(natural(self.hilly_m) * (1.0 - self.smooth), 1.0, 0.6 * self.rough)
    }
}

/// `natural`, in `[0, 1]`, once changed by hand.
#[inline]
pub fn by_hand(natural: f32, touch: f32) -> f32 {
    if touch > 0.0 { natural + (1.0 - natural) * touch } else { natural * (1.0 + touch) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Laid {
    tool: Tool,
    /// Radius of the brush & of its hard core (radians).
    reach: f32,
    core: f32,
    amount: f32,
    biome: Option<Biome>,
    /// Share of its height that counts for `Touch::hilly_m`.
    hilly: f32,
    /// Ball around the whole stroke.
    mid: Vec3,
    around: f32,
    /// Its points in `Hand::knots`.
    first: u32,
    last: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Knot {
    pos: Vec3,
    /// For smoothing: plane that follows the heights already given by hand around it (m, m per radian).
    mean_m: f32,
    slope: Vec3,
}

/// The strokes of a world, ready to be asked for at any point. The graphics card reads it too.
#[derive(Clone, Debug)]
pub struct Hand {
    /// Tells apart the strokes that move water; 0 without any.
    pub moves: u64,
    strokes: Vec<Laid>,
    knots: Vec<Knot>,
    /// Strokes that may reach square `b` of the faces of a cube, in order: `near[offsets[b]..offsets[b + 1]]`.
    offsets: Vec<u32>,
    near: Vec<u32>,
    noise: Noise3D,
    radius_m: f32,
}

/// Planes of smoothing strokes, by what tells apart all strokes up to them: each new stroke would have all of them worked
/// out again.
static PLANES: Mutex<BTreeMap<u64, Vec<(f32, Vec3)>>> = Mutex::new(BTreeMap::new());

/// Squares along the side of a face of the cube (~150 km).
const SQUARES: usize = 64;
/// How far around its squares `Hand::nears` looks (radians): further than rivers bend, on the widest cells.
const SLACK: f32 = 0.015;
/// Octaves of the noise that makes the ground rough, and how much finer each one is.
const OCTAVES: usize = 8;
const STEP: f32 = 2.1;

impl Hand {
    /// `strokes` come in the order in which they were painted.
    pub fn new(strokes: &[Stroke], seed: WorldSeed, radius_km: f32) -> Self {
        let mut out = Self {
            moves: 0,
            strokes: Vec::with_capacity(strokes.len()),
            knots: Vec::new(),
            offsets: Vec::new(),
            near: Vec::new(),
            noise: Noise3D::new(seed.stage_u64("hand")),
            radius_m: radius_km * 1000.0,
        };
        if strokes.is_empty() {
            return out;
        }
        let mut moving = DefaultHasher::new();
        (seed.0, radius_km.to_bits()).hash(&mut moving);
        for s in strokes {
            if s.moves_water() {
                s.hash(&mut moving);
                out.moves = moving.finish().max(1);
            }
            let reach = s.radius_km / radius_km;
            let first = out.knots.len();
            for &[lat, lon] in &s.path {
                let to = Vec3::from_lat_lon(lat.to_radians() as f32, lon.to_radians() as f32);
                // Straight on, a long way would pass below the ground.
                let from = out.knots[first..].last().map_or(to, |k| k.pos);
                let steps = (((to - from).length() / (0.4 * reach).sqrt()).ceil() as usize).clamp(1, 64);
                out.knots.extend((1..=steps).map(|k| Knot { pos: (from + (to - from) * (k as f32 / steps as f32)).normalize(), mean_m: 0.0, slope: Vec3::ZERO }));
            }
            let path = &out.knots[first..];
            let mid = path.iter().fold(Vec3::ZERO, |sum, k| sum + k.pos) * (1.0 / path.len() as f32);
            let around = path.iter().map(|k| (k.pos - mid).length()).fold(0.0, f32::max) + reach;
            if s.tool == Tool::Smooth {
                let known = PLANES.lock().unwrap_or_else(|e| e.into_inner()).get(&out.moves).cloned();
                let planes = known.unwrap_or_else(|| {
                    let found: Vec<(f32, Vec3)> = path.iter().map(|k| out.plane(k.pos, reach)).collect();
                    let mut all = PLANES.lock().unwrap_or_else(|e| e.into_inner());
                    if all.len() > 20_000 {
                        all.clear();
                    }
                    all.insert(out.moves, found.clone());
                    found
                });
                out.knots[first..].iter_mut().zip(planes).for_each(|(k, plane)| (k.mean_m, k.slope) = plane);
            }
            out.strokes.push(Laid {
                tool: s.tool,
                reach,
                // A perfect edge would be a wall without thickness.
                core: reach * s.hardness.min(0.97),
                amount: s.amount,
                biome: s.biome,
                hilly: lerp(1.0, 0.35, smoothstep(40.0, 150.0, s.radius_km)),
                mid,
                around,
                first: first as u32,
                last: out.knots.len() as u32 - 1,
            });
        }
        // Half the diagonal of a square, at most
        let wide = std::f32::consts::SQRT_2 / SQUARES as f32 + SLACK;
        let mut offsets = vec![0u32];
        for b in 0..6 * SQUARES * SQUARES {
            let at = |v: usize| (2 * v + 1) as f32 / SQUARES as f32 - 1.0;
            let middle = square_dir(b / (SQUARES * SQUARES), at(b % SQUARES), at(b / SQUARES % SQUARES));
            out.near.extend((0..out.strokes.len()).filter(|&k| {
                let s = &out.strokes[k];
                (s.mid - middle).length() < s.around + wide
            }).map(|k| k as u32));
            offsets.push(out.near.len() as u32);
        }
        out.offsets = offsets;
        out
    }

    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    /// False only if nothing changed within `SLACK` of a point.
    pub fn nears(&self, dir: Vec3) -> bool {
        let b = if self.offsets.is_empty() { return false } else { square_of([dir.x, dir.y, dir.z].map(f64::from)) };
        self.offsets[b] < self.offsets[b + 1]
    }

    /// Balls (middle & radius) out of which two hands of the same world change the same things.
    pub fn apart(&self, other: &Self) -> Vec<(Vec3, f32)> {
        let same = |(a, b): &(&Laid, &Laid)| a == b && self.knots[a.first as usize..=a.last as usize] == other.knots[b.first as usize..=b.last as usize];
        let same = self.strokes.iter().zip(&other.strokes).take_while(same).count();
        self.strokes[same..].iter().chain(&other.strokes[same..]).map(|s| (s.mid, s.around)).collect()
    }

    /// Strokes that dug the ground: middle & radius of the ball around each one, and radius of its brush (radians).
    pub fn digs(&self) -> impl Iterator<Item = (Vec3, f32, f32)> + '_ {
        self.strokes.iter().filter(|s| s.tool == Tool::Raise && s.amount < 0.0).map(|s| (s.mid, s.around, s.reach))
    }

    /// The same for strokes that painted a lake.
    pub fn lakes(&self) -> impl Iterator<Item = (Vec3, f32, f32)> + '_ {
        self.strokes.iter().filter(|s| s.tool == Tool::Lake && s.amount > 0.0).map(|s| (s.mid, s.around, s.reach))
    }

    /// All changes at a point. `nyquist` is the highest frequency of noise worth adding.
    #[inline]
    pub fn at(&self, dir: [f64; 3], nyquist: f32) -> Touch {
        let mut out = Touch::default();
        if self.offsets.is_empty() {
            return out;
        }
        let b = square_of(dir);
        for &k in &self.near[self.offsets[b] as usize..self.offsets[b + 1] as usize] {
            self.apply(&self.strokes[k as usize], dir, nyquist, &mut out);
        }
        out
    }

    fn apply(&self, s: &Laid, dir: [f64; 3], nyquist: f32, out: &mut Touch) {
        let rel = |p: Vec3| Vec3::new((dir[0] - f64::from(p.x)) as f32, (dir[1] - f64::from(p.y)) as f32, (dir[2] - f64::from(p.z)) as f32);
        if rel(s.mid).length_sq() >= s.around * s.around {
            return;
        }
        // Closest point of the path
        let path = &self.knots[s.first as usize..=s.last as usize];
        let (mut away, mut at, mut along) = (rel(path[0].pos).length_sq(), 0, 0.0f32);
        for k in 1..path.len() {
            let (from, way) = (rel(path[k - 1].pos), path[k].pos - path[k - 1].pos);
            let t = (from.dot(way) / way.length_sq().max(1e-20)).clamp(0.0, 1.0);
            let d = (from - way * t).length_sq();
            if d < away {
                (away, at, along) = (d, k - 1, t);
            }
        }
        let share = 1.0 - smoothstep(s.core, s.reach, away.sqrt());
        if share <= 0.0 {
            return;
        }
        // Shores & the borders of biomes wind.
        let share = if matches!(s.tool, Tool::Lake | Tool::Biome) {
            let freq = 1.5 / s.reach.min(20_000.0 / self.radius_m);
            (share + 3.0 * share * (1.0 - share) * self.noise.fbm_fine(dir, 5, f64::from(freq), 2.1, 0.55)).clamp(0.0, 1.0)
        } else {
            share
        };
        let part = s.amount * share;
        let blend = |v: &mut f32| *v = lerp(*v, part.signum(), part.abs());
        match s.tool {
            Tool::Raise => {
                out.lift_m += part;
                out.hilly_m += part.abs() * s.hilly;
                out.dug_m += (-part).max(0.0);
            }
            Tool::Smooth => {
                let (a, b) = (&path[at], &path[(at + 1).min(path.len() - 1)]);
                let plane = |k: &Knot| k.mean_m + k.slope.dot(rel(k.pos));
                out.lift_m = lerp(out.lift_m, lerp(plane(a), plane(b), along), part);
                out.smooth = lerp(out.smooth, 1.0, part);
                out.rough *= 1.0 - part;
                out.hilly_m *= 1.0 - part;
                out.dug_m *= 1.0 - part;
            }
            Tool::Rough => {
                let height = self.bumps_m(s, dir, nyquist);
                out.lift_m += height.0 * part;
                out.hilly_m += height.1 * part;
                out.rough = lerp(out.rough, 1.0, part);
                out.smooth *= 1.0 - part;
            }
            Tool::Trees => blend(&mut out.trees),
            Tool::Grass => blend(&mut out.grass),
            Tool::Rocks => blend(&mut out.rocks),
            Tool::Snow => blend(&mut out.snow),
            Tool::Sand => blend(&mut out.sand),
            Tool::Lake => blend(&mut out.lake),
            Tool::Biome if part <= 0.0 => out.settled *= 1.0 + part,
            Tool::Biome => {
                // Both hemispheres share the same means.
                let Some((biome, home)) = s.biome.and_then(|b| Some((b, b.home(true)?))) else { return };
                let left = out.settled * (1.0 - part);
                let mix = |a: f32, b: f32| (a * left + b * part) / (left + part);
                (out.temp_c, out.moisture) = (mix(out.temp_c, home.temp_c), mix(out.moisture, home.moisture()));
                if part >= left {
                    out.biome = Some(biome);
                }
                out.settled = left + part;
            }
        }
    }

    /// Hills that fit in the brush, at a point, and how high they are on the whole (m).
    fn bumps_m(&self, s: &Laid, dir: [f64; 3], nyquist: f32) -> (f32, f32) {
        // Wider brushes make more hills rather than larger ones.
        let wide = s.reach.min(30_000.0 / self.radius_m);
        let high_m = 0.025 * wide * self.radius_m;
        // Hills rise from the ground as it was; only the finer ones on their sides also dent it.
        let (mut freq, mut amp, mut sum, mut hill) = (1.0 / wide, 1.0f32, 0.0f32, 0.0f32);
        for k in 0..OCTAVES {
            let seen = ((nyquist - freq) / (0.5 * nyquist)).clamp(0.0, 1.0);
            if seen <= 0.0 {
                break;
            }
            // Crests are sharper than hollows.
            let crest = (1.0 - 1.5 * self.noise.fbm_fine(dir, 1, f64::from(freq), 2.0, 0.5).abs()).max(0.0).powi(2);
            if k == 0 {
                hill = crest;
                sum = crest * seen;
            } else {
                sum += (crest - 0.45) * (0.25 + 0.75 * hill) * amp * seen;
            }
            amp *= 0.52;
            freq *= STEP;
        }
        (sum * high_m, high_m)
    }

    /// Plane that follows the heights given by the strokes so far, over a disc.
    fn plane(&self, middle: Vec3, reach: f32) -> (f32, Vec3) {
        const RINGS: usize = 3;
        const SPOKES: usize = 12;
        let (east, north) = middle.tangent_basis();
        let height = |p: Vec3| {
            let mut touch = Touch::default();
            let dir = [f64::from(p.x), f64::from(p.y), f64::from(p.z)];
            // The bumps of rough ground are what must go: only their mean stays.
            self.strokes.iter().for_each(|s| self.apply(s, dir, 2.0 / reach, &mut touch));
            touch.lift_m
        };
        let (mut sum, mut slope, mut total, mut spread) = (height(middle), Vec3::ZERO, 1.0f32, 0.0f32);
        for k in 0..RINGS * SPOKES {
            let run = reach * (k / SPOKES + 1) as f32 / RINGS as f32;
            let (sin, cos) = (std::f32::consts::TAU * (k % SPOKES) as f32 / SPOKES as f32).sin_cos();
            let way = (east * cos + north * sin) * run;
            let h = height((middle + way).normalize());
            sum += h;
            slope = slope + way * h;
            total += 1.0;
            spread += 0.5 * run * run;
        }
        (sum / total, slope * (1.0 / spread))
    }
}

fn square_dir(face: usize, u: f32, v: f32) -> Vec3 {
    let p = if face & 1 == 0 { 1.0 } else { -1.0 };
    match face / 2 {
        0 => Vec3::new(p, u, v),
        1 => Vec3::new(u, p, v),
        _ => Vec3::new(u, v, p),
    }
    .normalize()
}

/// Square of the index that holds a direction.
#[inline]
fn square_of(d: [f64; 3]) -> usize {
    let [x, y, z] = d.map(|c| c as f32);
    let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
    let (axis, lead, u, v) = if ax >= ay && ax >= az { (0, x, y, z) } else if ay >= az { (1, y, x, z) } else { (2, z, x, y) };
    let at = |c: f32| (((c / lead.abs() + 1.0) * 0.5 * SQUARES as f32) as usize).min(SQUARES - 1);
    ((2 * axis + (lead < 0.0) as usize) * SQUARES + at(v)) * SQUARES + at(u)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(tool: Tool, radius_km: f32, hardness: f32, amount: f32, path: &[[f64; 2]]) -> Stroke {
        Stroke { tool, radius_km, hardness, amount, biome: None, path: path.to_vec() }
    }

    fn hand(strokes: &[Stroke]) -> Hand {
        Hand::new(strokes, WorldSeed(7), 6371.0)
    }

    /// Changes `km` north of a point of the equator.
    fn north(h: &Hand, lon: f64, km: f64) -> Touch {
        let ((slat, clat), (slon, clon)) = ((km / 6371.0).sin_cos(), lon.to_radians().sin_cos());
        h.at([clat * clon, slat, clat * slon], 1e5)
    }

    #[test]
    fn a_stroke_fades_from_its_core_to_its_edge_and_acts_once() {
        let there_and_back = [[0.0, 10.0], [0.0, 14.0], [0.0, 10.0]];
        let h = hand(&[stroke(Tool::Raise, 50.0, 0.5, 800.0, &there_and_back)]);
        for lon in [10.0, 11.3, 14.0] {
            assert!((north(&h, lon, 0.0).lift_m - 800.0).abs() < 0.5 && (north(&h, lon, 24.0).lift_m - 800.0).abs() < 0.5);
            let edge = north(&h, lon, 37.5).lift_m;
            assert!((edge - 400.0).abs() < 10.0, "{edge}");
            assert_eq!(north(&h, lon, 50.5).lift_m, 0.0);
        }
        assert_eq!(north(&h, 200.0, 0.0).lift_m, 0.0);
        // A quick flick of a small brush leaves no gap.
        let far = hand(&[stroke(Tool::Raise, 3.0, 0.5, 800.0, &[[0.0, 10.0], [0.0, 50.0]])]);
        assert!((0..80).all(|k| north(&far, 10.0 + 0.5 * f64::from(k), 0.0).lift_m > 700.0));
        let twice = hand(&[stroke(Tool::Raise, 50.0, 0.5, 800.0, &there_and_back), stroke(Tool::Raise, 20.0, 1.0, -300.0, &[[0.0, 12.0]])]);
        assert!((north(&twice, 12.0, 0.0).lift_m - 500.0).abs() < 0.5);
    }

    #[test]
    fn strokes_are_found_from_everywhere_they_reach() {
        // Across the corners & edges of the cube, the poles & the date line
        for path in [vec![[35.26, 45.0]], vec![[89.9, 0.0]], vec![[-3.0, 179.5], [4.0, -179.0]], vec![[0.0, 44.0], [0.0, 46.0]]] {
            for radius_km in [3.0, 300.0, 3000.0] {
                let s = stroke(Tool::Raise, radius_km, 0.4, 100.0, &path);
                let h = hand(&[s]);
                for k in 0..4000 {
                    let (ring, turn) = (k as f32 / 4000.0, k as f32 * 2.399);
                    let from = h.knots[k % h.knots.len()].pos;
                    let (e, n) = from.tangent_basis();
                    let p = (from + (e * turn.cos() + n * turn.sin()) * (1.2 * ring * radius_km / 6371.0)).normalize();
                    let dir = [p.x, p.y, p.z].map(f64::from);
                    let mut all = Touch::default();
                    h.apply(&h.strokes[0], dir, 1e5, &mut all);
                    assert_eq!(all.lift_m, h.at(dir, 1e5).lift_m, "{path:?} {radius_km} {p:?}");
                }
            }
        }
    }

    #[test]
    fn smoothing_turns_a_step_into_a_slope() {
        let step = stroke(Tool::Raise, 100.0, 0.95, 1000.0, &[[0.0, 20.0]]);
        // Largest rise over 1 km, across the edge
        let steepest = |h: &Hand| (60..140).map(|k| (north(h, 20.0, f64::from(k)).lift_m - north(h, 20.0, f64::from(k + 1)).lift_m).abs()).fold(0.0, f32::max);
        let raw = hand(&[step.clone()]);
        let even = hand(&[step, stroke(Tool::Smooth, 40.0, 0.3, 1.0, &[[0.87, 20.0]])]);
        assert!(steepest(&raw) > 200.0 && steepest(&even) < 60.0, "{} then {}", steepest(&raw), steepest(&even));
        assert!(north(&even, 20.0, 0.0).lift_m > 999.0);
    }

    #[test]
    fn elements_are_added_and_removed() {
        let at = |strokes: &[Stroke]| north(&hand(strokes), 0.0, 0.0).trees;
        let (add, cut) = (stroke(Tool::Trees, 10.0, 0.5, 0.6, &[[0.0, 0.0]]), stroke(Tool::Trees, 10.0, 0.5, -1.0, &[[0.0, 0.0]]));
        assert!((at(&[add.clone()]) - 0.6).abs() < 1e-5 && (at(&[add.clone(), add.clone()]) - 0.84).abs() < 1e-5);
        assert_eq!(at(&[add, cut]), -1.0);
        assert!(by_hand(0.3, 1.0) == 1.0 && by_hand(0.3, -1.0) == 0.0 && by_hand(0.3, 0.0) == 0.3);
    }

    #[test]
    fn the_last_biome_painted_wins() {
        let paint = |biome, amount| Stroke { biome: Some(biome), ..stroke(Tool::Biome, 50.0, 0.8, amount, &[[0.0, 0.0]]) };
        let at = |s: &[Stroke]| north(&hand(s), 0.0, 0.0);
        let both = at(&[paint(Biome::Tundra, 1.0), paint(Biome::Savanna, 1.0)]);
        assert!(both.biome == Some(Biome::Savanna) && both.settled == 1.0 && (both.temp_c - 25.0).abs() < 0.01);
        assert_eq!(at(&[paint(Biome::Tundra, 1.0), paint(Biome::Tundra, -1.0)]).settled, 0.0);
        assert!(paint(Biome::DeepOcean, 1.0).clamped().is_none() && stroke(Tool::Biome, 5.0, 0.5, 1.0, &[[0.0, 0.0]]).clamped().is_none());
    }

    #[test]
    fn damaged_strokes_are_refused_and_wild_ones_tamed() {
        let read = |json: &str| serde_json::from_str::<Stroke>(json).ok().and_then(Stroke::clamped);
        let whole = r#"{"tool":"raise","radius_km":25,"hardness":0.5,"amount":300,"path":[[12.5,-70.25]]}"#;
        let stroke = read(whole).unwrap();
        assert_eq!(serde_json::from_str::<Stroke>(&serde_json::to_string(&stroke).unwrap()).unwrap(), stroke);
        assert!(read(&whole.replace("[[12.5,-70.25]]", "[]")).is_none());
        assert!(read(&whole.replace("25,", "1e60,")).is_none() && read(&whole.replace("12.5", "1e300")).is_none());
        assert!(read(&whole.replace("raise", "explode")).is_none());
        let wild = read(&whole.replace("300", "1e9").replace("25,", "0.0001,")).unwrap();
        assert_eq!((wild.amount, wild.radius_km), (6000.0, 0.2));
    }
}
