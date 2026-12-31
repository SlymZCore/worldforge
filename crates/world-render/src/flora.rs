//! Woods, meadows & boulders: patches of color seen from afar, and the plants & stones that stand on
//! the ground close by.

use crate::lod::{SampledPoint, TILE_MESH_RES, TILE_TEX_RES};
use crate::mantle::Lie;
use crate::palette::{lerp_rgb, scale_rgb};
use crate::woods::{self, Land, Lay, BROAD, OCTAVES, PATCH_M, PATCH_STEP, RELIEF_SEEN_M};
use rayon::prelude::*;
use world_core::hand::by_hand;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::rock::RockFamily;
use world_core::{Biome, Rock, Surface};

/// Pixels at least this fine (m) tell woods from meadows.
pub const SEEN_FROM_M: f32 = 700.0;
/// Levels that carry trees & boulders, then grass & stones. In between, those of the parent stay.
pub const SCATTER_LEVELS: [u8; 2] = [14, 16];

/// Plants & stones known by `static/trees.js`, in the same order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Kind {
    Spruce,
    Pine,
    Larch,
    Fir,
    Redwood,
    Cypress,
    StonePine,
    Oak,
    Beech,
    Maple,
    Birch,
    Poplar,
    Willow,
    Olive,
    HolmOak,
    Magnolia,
    Acacia,
    Baobab,
    Teak,
    Kapok,
    Dipterocarp,
    Fig,
    CoconutPalm,
    DatePalm,
    Mangrove,
    TreeFern,
    Bamboo,
    Saguaro,
    JoshuaTree,
    Saxaul,
    Bush,
    MountainPine,
    Heath,
    Fern,
    Sage,
    Block,
    Boulder,
    Column,
    Grass,
    Flower,
}
const KINDS: usize = 40;

impl Kind {
    /// Height of a grown plant (m), from the smallest to the largest usual one.
    fn height_m(self) -> (f32, f32) {
        use Kind::*;
        match self {
            Spruce => (12.0, 30.0),
            Pine => (11.0, 26.0),
            Larch => (12.0, 28.0),
            Fir => (22.0, 48.0),
            Redwood => (45.0, 85.0),
            Cypress => (9.0, 20.0),
            StonePine => (10.0, 20.0),
            Oak => (14.0, 27.0),
            Beech => (17.0, 32.0),
            Maple => (12.0, 25.0),
            Birch => (10.0, 21.0),
            Poplar => (16.0, 30.0),
            Willow => (8.0, 16.0),
            Olive => (4.0, 8.5),
            HolmOak => (6.0, 14.0),
            Magnolia => (12.0, 24.0),
            Acacia => (6.0, 14.0),
            Baobab => (11.0, 22.0),
            Teak => (15.0, 30.0),
            Kapok => (42.0, 62.0),
            Dipterocarp => (28.0, 50.0),
            Fig => (16.0, 30.0),
            CoconutPalm => (12.0, 25.0),
            DatePalm => (9.0, 19.0),
            Mangrove => (5.0, 13.0),
            TreeFern => (3.0, 8.0),
            Bamboo => (7.0, 16.0),
            Saguaro => (4.0, 11.0),
            JoshuaTree => (3.5, 9.0),
            Saxaul => (1.8, 5.0),
            Bush => (0.9, 2.6),
            MountainPine => (0.8, 2.4),
            Heath => (0.25, 0.7),
            Fern => (0.5, 1.2),
            Sage => (0.4, 1.1),
            _ => (0.5, 1.0),
        }
    }

    /// How quickly it settles on open ground (1) or how well it grows in the shade of others (-1),
    /// and whether it likes damp (1) or dry ground (-1).
    fn habits(self) -> (f32, f32) {
        use Kind::*;
        match self {
            Birch => (1.0, 0.0),
            Poplar => (1.0, 0.4),
            Pine => (0.8, -0.8),
            Larch => (0.7, -0.1),
            Spruce => (-0.3, 0.5),
            Fir => (-0.6, 0.5),
            Redwood => (-0.8, 0.8),
            Oak => (-0.1, -0.6),
            Beech => (-0.9, 0.2),
            Maple => (0.2, 0.5),
            StonePine => (0.6, -0.5),
            Cypress => (0.1, -0.7),
            Olive => (0.2, -0.7),
            HolmOak => (-0.4, 0.4),
            Magnolia => (-0.6, 0.3),
            Acacia => (0.6, -0.3),
            Baobab => (-0.8, -0.2),
            Teak => (0.2, -0.6),
            Kapok => (0.2, 0.2),
            Dipterocarp => (-0.8, -0.1),
            Fig => (0.0, 0.6),
            TreeFern => (0.3, 0.9),
            Bamboo => (0.9, 0.4),
            _ => (0.0, 0.0),
        }
    }
}
/// Bytes of an item: u, v (u16), height (f32), kind, size, turn, height of the trees around, red, green, blue, their share.
const ITEM: usize = 16;

/// Plants of a biome.
struct Flora {
    /// Trees, with the share of each.
    trees: &'static [(Kind, f32)],
    /// Trees found along the water instead.
    banks: &'static [(Kind, f32)],
    /// Trees stand apart rather than in woods.
    open: bool,
    /// Undergrowth & bushes, and how common they are, in `[0, 1]`.
    shrubs: &'static [(Kind, f32)],
    bushy: f32,
    flowers: f32,
}

fn flora_of(b: Biome) -> Flora {
    use Kind::*;
    const TEMPERATE_BANKS: &[(Kind, f32)] = &[(Willow, 0.5), (Poplar, 0.5)];
    const PALMS: &[(Kind, f32)] = &[(DatePalm, 1.0)];
    let f = |trees, banks, open, shrubs, bushy, flowers| Flora { trees, banks, open, shrubs, bushy, flowers };
    match b {
        Biome::BorealForest => f(&[(Spruce, 0.46), (Pine, 0.20), (Larch, 0.16), (Birch, 0.18)], &[(Birch, 0.6), (Spruce, 0.4)], false, &[(Heath, 0.6), (Bush, 0.4)], 0.25, 0.05),
        Biome::TemperateForest => f(&[(Oak, 0.30), (Beech, 0.30), (Maple, 0.16), (Birch, 0.10), (Fir, 0.14)], TEMPERATE_BANKS, false, &[(Bush, 0.6), (Fern, 0.4)], 0.14, 0.14),
        Biome::TemperateRainforest => f(&[(Fir, 0.46), (Redwood, 0.14), (Spruce, 0.16), (Maple, 0.24)], &[(Maple, 0.6), (Fir, 0.4)], false, &[(Fern, 0.8), (Bush, 0.2)], 0.35, 0.06),
        Biome::TemperateGrassland => f(&[(Oak, 0.55), (Poplar, 0.25), (Birch, 0.20)], TEMPERATE_BANKS, false, &[(Bush, 1.0)], 0.04, 0.16),
        Biome::Mediterranean => f(&[(HolmOak, 0.38), (Olive, 0.24), (StonePine, 0.22), (Cypress, 0.16)], &[(Poplar, 0.6), (Willow, 0.4)], false, &[(Bush, 0.6), (Sage, 0.4)], 0.45, 0.10),
        Biome::SubtropicalForest => f(&[(Magnolia, 0.42), (Oak, 0.20), (Pine, 0.16), (Bamboo, 0.12), (TreeFern, 0.10)], &[(Bamboo, 0.5), (Willow, 0.5)], false, &[(Fern, 0.5), (Bush, 0.5)], 0.25, 0.08),
        Biome::Savanna => f(&[(Acacia, 0.86), (Teak, 0.10), (Baobab, 0.04)], &[(Fig, 0.6), (Acacia, 0.4)], true, &[(Bush, 1.0)], 0.10, 0.02),
        Biome::XericShrubland => f(&[(Acacia, 0.46), (JoshuaTree, 0.27), (Saguaro, 0.27)], &[(Acacia, 0.7), (DatePalm, 0.3)], true, &[(Sage, 0.7), (Bush, 0.3)], 0.45, 0.02),
        Biome::TropicalSeasonalForest => f(&[(Teak, 0.42), (Dipterocarp, 0.24), (Fig, 0.18), (Kapok, 0.06), (Bamboo, 0.10)], &[(Fig, 0.6), (Bamboo, 0.4)], false, &[(Bush, 0.6), (Fern, 0.4)], 0.25, 0.04),
        Biome::TropicalRainforest => f(&[(Dipterocarp, 0.50), (Fig, 0.17), (Kapok, 0.09), (TreeFern, 0.13), (Magnolia, 0.11)], &[(Fig, 0.6), (TreeFern, 0.4)], false, &[(Fern, 0.6), (Bush, 0.4)], 0.45, 0.04),
        Biome::Mangrove => f(&[(Mangrove, 1.0)], &[(Mangrove, 1.0)], false, &[(Bush, 1.0)], 0.15, 0.0),
        Biome::SubtropicalDesert => f(&[(Saguaro, 0.55), (JoshuaTree, 0.45)], PALMS, true, &[(Sage, 1.0)], 0.5, 0.0),
        Biome::ColdDesert => f(&[(Saxaul, 1.0)], &[(Poplar, 0.7), (Saxaul, 0.3)], true, &[(Sage, 1.0)], 0.55, 0.0),
        Biome::Tundra | Biome::PolarDesert => f(&[(MountainPine, 1.0)], &[(Bush, 1.0)], true, &[(Heath, 1.0)], 0.40, 0.07),
        Biome::AlpineMeadow => f(&[(Larch, 0.55), (Spruce, 0.45)], &[(Larch, 1.0)], true, &[(MountainPine, 0.5), (Heath, 0.5)], 0.18, 0.24),
        _ => f(&[(Bush, 1.0)], &[(Bush, 1.0)], true, &[(Heath, 1.0)], 0.1, 0.02),
    }
}

/// What trees planted by hand make of a land too dry or cold for woods.
fn planted(temp_c: f32, humidity: f32) -> Biome {
    match (temp_c, humidity) {
        (..5.0, _) => Biome::BorealForest,
        (..14.0, _) => Biome::TemperateForest,
        (..20.0, _) => Biome::Mediterranean,
        (_, ..0.5) => Biome::Savanna,
        _ => Biome::TropicalSeasonalForest,
    }
}

/// Colors of dense woods & of meadows in a climate. Biomes have borders, climates do not: colors taken from
/// biomes would draw lines across the land. Columns go from cold to hot, rows from dry to wet.
fn climate_colors(temp_c: f32, humidity: f32) -> ([u8; 3], [u8; 3]) {
    const HUMIDITY: [f32; 5] = [0.15, 0.45, 0.80, 1.20, 2.10];
    const WOODS: [[[u8; 3]; 3]; 5] = [
        [[104, 108, 80], [116, 116, 78], [122, 120, 72]],
        [[78, 90, 62], [96, 106, 60], [100, 110, 56]],
        [[50, 72, 48], [66, 92, 46], [70, 100, 44]],
        [[42, 62, 45], [54, 84, 42], [58, 94, 41]],
        [[38, 58, 43], [44, 76, 42], [32, 70, 36]],
    ];
    const MEADOWS: [[[u8; 3]; 3]; 5] = [
        [[168, 160, 126], [184, 168, 124], [206, 178, 122]],
        [[148, 150, 108], [172, 166, 102], [190, 166, 104]],
        [[124, 136, 90], [158, 162, 88], [186, 170, 92]],
        [[114, 130, 85], [136, 158, 79], [146, 156, 74]],
        [[110, 128, 84], [114, 146, 74], [90, 134, 55]],
    ];
    let row = HUMIDITY.iter().rposition(|&h| h <= humidity).unwrap_or(0).min(3);
    let wet = ((humidity - HUMIDITY[row]) / (HUMIDITY[row + 1] - HUMIDITY[row])).clamp(0.0, 1.0);
    let (mild, hot) = (smoothstep(0.0, 9.0, temp_c), smoothstep(14.0, 23.0, temp_c));
    let pick = |t: &[[[u8; 3]; 3]; 5]| {
        let line = |r: usize| lerp_rgb(lerp_rgb(t[r][0], t[r][1], mild), t[r][2], hot);
        lerp_rgb(line(row), line(row + 1), wet)
    };
    (pick(&WOODS), pick(&MEADOWS))
}

/// Large plants of lands too dry or cold to count as wooded, per patch of ground.
fn lone_plants(b: Biome) -> f32 {
    match b {
        Biome::XericShrubland => 0.035,
        Biome::ColdDesert => 0.020,
        Biome::SubtropicalDesert => 0.008,
        Biome::AlpineMeadow => 0.004,
        Biome::Tundra => 0.03,
        _ => 0.0,
    }
}

/// Picks a kind from its share of the mix.
fn draw(mix: &[(Kind, f32)], mut at: f32) -> Kind {
    for &(kind, share) in mix {
        at -= share;
        if at <= 0.0 {
            return kind;
        }
    }
    mix[0].0
}

/// Picks a tree from its share of the mix, and from the age & dampness of the place.
fn draw_tree(mix: &[(Kind, f32)], c: &Cover, at: f32) -> Kind {
    let weight = |&(kind, share): &(Kind, f32)| {
        let (pioneer, damp) = kind.habits();
        share * (2.4 * pioneer * (c.young - 0.25) + 1.5 * damp * c.lay.damp()).exp()
    };
    let mut left = at * mix.iter().map(weight).sum::<f32>();
    for m in mix {
        left -= weight(m);
        if left <= 0.0 {
            return m.0;
        }
    }
    mix[0].0
}

/// Plants at one pixel.
#[derive(Clone, Copy)]
pub struct Cover {
    trees: f32,
    grass: f32,
    /// 1 in a wood, 0 in a meadow.
    wood: f32,
    /// Changes from one stand of trees to the next.
    patch: f32,
    /// Trees of open lands: about 1 on average, more in groves.
    grove: f32,
    /// Recent clearings, and young woods, in `[0, 1]`.
    open: f32,
    young: f32,
    lay: Lay,
    /// Colors of dense woods & of meadows in this climate.
    tones: ([u8; 3], [u8; 3]),
    biome: Biome,
}

/// Woods as seen from space: the very same as on the map, or they would move as one comes closer.
#[derive(Clone, Copy, Default)]
pub struct Woods {
    /// Share of the ground under trees.
    pub canopy: f32,
    pub wood: f32,
    /// Colors of the trees & of the grass between them.
    pub trees: [u8; 3],
    pub meadow: [u8; 3],
}

impl Cover {
    pub fn wood(&self) -> f32 {
        self.wood
    }

    pub fn lay(&self) -> Lay {
        self.lay
    }

    /// Share of the ground under trees, in woods or apart.
    fn canopy(&self) -> f32 {
        if flora_of(self.biome).open { (self.trees * 0.5 * self.grove).min(0.8).max(self.wood) } else { self.wood }
    }

    pub fn from_space(&self) -> Woods {
        let (trees, meadow) = self.colors();
        Woods { canopy: self.canopy(), wood: self.wood, trees, meadow }
    }

    /// Colors of the trees & of the grass between them.
    fn colors(&self) -> ([u8; 3], [u8; 3]) {
        let (forest, meadow) = self.tones;
        // Old stands are dark & uneven, young ones lighter; neighbors seldom have the same mix of trees.
        let canopy = lerp_rgb(forest, lerp_rgb(forest, [112, 140, 70], 0.30), self.young);
        let canopy = scale_rgb(canopy, 1.0 + 0.22 * self.patch.clamp(-0.5, 0.5) - 0.13 * self.lay.damp());
        (canopy, lerp_rgb(meadow, [116, 106, 78], 0.40 * self.open))
    }

    /// `trees` & `grass` are what was changed by hand.
    pub fn paint(&self, c: [u8; 3], pixel_m: f32, trees: f32, grass: f32) -> [u8; 3] {
        let share = self.canopy();
        let (canopy, floor) = self.colors();
        let plants = lerp_rgb(floor, canopy, share);
        let seen = smoothstep(SEEN_FROM_M, 0.25 * SEEN_FROM_M, pixel_m);
        // The colors of the climate know nothing of what was planted or cut.
        let c = lerp_rgb(c, if trees > 0.0 { canopy } else { floor }, 0.8 * trees.abs());
        let c = if grass > 0.0 { lerp_rgb(c, floor, 0.7 * grass * (1.0 - share)) } else { lerp_rgb(c, [142, 122, 94], -0.85 * grass * (1.0 - share)) };
        // Open ground keeps more of the colors of its climate, which change without a limit.
        lerp_rgb(c, plants, (self.trees + self.grass).min(1.0) * lerp(0.45, 0.82, share) * seen)
    }
}

/// Climate & wind at one node.
#[derive(Clone, Copy)]
pub(crate) struct Node {
    trees: f32,
    grass: f32,
    humidity: f32,
    wind: Vec3,
    biome: Biome,
}

impl Node {
    #[inline]
    pub(crate) fn new(s: &SampledPoint, surface: impl Fn(&SampledPoint) -> (Surface, Vec3)) -> Self {
        if s.elev_m <= 0.0 {
            return Self { trees: 0.0, grass: 0.0, humidity: 1.0, wind: Vec3::ZERO, biome: Biome::ShallowOcean };
        }
        let (g, wind) = surface(s);
        Self { trees: g.trees, grass: g.grass, humidity: g.humidity, wind, biome: g.biome }
    }
}

/// Outline & age of woods at one pixel.
#[derive(Clone, Copy, Default)]
pub(crate) struct Spot {
    /// Where woods grow first, in about `[-0.5, 0.5]`.
    patch: f32,
    grove: f32,
    open: f32,
    young: f32,
    /// Shift of the borders between biomes, in about `[-1, 1]`.
    ragged: [f32; 2],
}

/// Plants of a tile. Climate varies slowly: it is looked up every few pixels.
pub struct CoverGrid {
    side: usize,
    nodes: Vec<Node>,
    pad: usize,
    /// First pixel of the tile & its margin on the whole face.
    first: (i32, i32),
    land: Option<Land>,
    /// How much of the relief that pixels can show matters to trees.
    relief_seen: f32,
    /// Spread of the outline of woods that is too fine for the pixels: they then hold a share of wood.
    hidden: f32,
    spots: Vec<Spot>,
}

pub(crate) const STRIDE: usize = 4;

impl CoverGrid {
    /// `surface` also gives the wind.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        noise: &Noise3D,
        samples: &[SampledPoint],
        pad: usize,
        first: (i32, i32),
        land: Option<Land>,
        dir: &(dyn Fn(usize, usize) -> [f64; 3] + Sync),
        (radius_m, pixel_m): (f32, f32),
        surface: impl Fn(usize, usize, &SampledPoint) -> (Surface, Vec3) + Sync,
    ) -> Self {
        let side = pad.div_ceil(STRIDE) + 1;
        let nodes = (0..side * side)
            .into_par_iter()
            .map(|k| {
                let (x, y) = (((k % side) * STRIDE).min(pad - 1), ((k / side) * STRIDE).min(pad - 1));
                Node::new(&samples[y * pad + x], |s| surface(x, y, s))
            })
            .collect();
        let mut grid = Self::bare(nodes, pad, first, land, pixel_m);
        let mut spots = vec![Spot::default(); pad * pad];
        spots.par_chunks_exact_mut(pad).enumerate().for_each(|(y, row)| {
            for (x, out) in row.iter_mut().enumerate() {
                let s = &samples[y * pad + x];
                if s.elev_m <= 0.0 {
                    continue;
                }
                *out = grid.spot(noise, s, dir(x, y), (x, y), radius_m, pixel_m);
            }
        });
        grid.spots = spots;
        grid
    }

    /// The grid before its spots.
    pub(crate) fn bare(nodes: Vec<Node>, pad: usize, first: (i32, i32), land: Option<Land>, pixel_m: f32) -> Self {
        let side = pad.div_ceil(STRIDE) + 1;
        // Waves too short for the pixels fade out; what they would have drawn is kept as a blur.
        let shown = |wave_m: f32| smoothstep(0.5, 0.2, pixel_m / wave_m);
        let fine = |k: usize| (PATCH_M / PATCH_STEP.powi(k as i32), 0.62f32.powi(k as i32));
        let missing = BROAD.into_iter().chain((0..OCTAVES).map(fine)).map(|(wave_m, amp)| (amp * (1.0 - shown(wave_m))).powi(2)).sum::<f32>();
        // Noise strays by ~0.25 from its mean; an edge twice as wide holds nearly all of it.
        let hidden = 0.55 * 0.95 * 0.25 * 2.0 * missing.sqrt();
        let relief_seen = smoothstep(RELIEF_SEEN_M, 0.4 * RELIEF_SEEN_M, pixel_m);
        Self { side, nodes, pad, first, land, relief_seen, hidden, spots: Vec::new() }
    }

    pub(crate) fn set_spots(&mut self, spots: Vec<Spot>) {
        self.spots = spots;
    }

    #[inline]
    pub(crate) fn spot(&self, noise: &Noise3D, s: &SampledPoint, here: [f64; 3], (x, y): (usize, usize), radius_m: f32, pixel_m: f32) -> Spot {
        let mut out = Spot::default();
        let shown = |wave_m: f32| smoothstep(0.5, 0.2, pixel_m / wave_m);
        let freq0 = radius_m / PATCH_M;
        // Woods 3 km wide with ragged edges & clearings, drawn out into lobes & tongues
        let bend = |salt: f64| noise.fbm_fine(here.map(|c| c + salt), 1, f64::from(freq0 * 0.55), 2.0, 0.5) * 0.75 / freq0;
        let bent = [bend(0.71), bend(1.13), bend(1.57)];
        let d = [0, 1, 2].map(|k| here[k] + 0.37 + f64::from(bent[k]));
        let mut octaves = [0.0f32; OCTAVES];
        let (mut freq, mut amp, mut sum) = (freq0, 1.0f32, 0.0f32);
        for (wave_m, amp) in BROAD {
            let seen = shown(wave_m);
            if seen <= 0.0 {
                break;
            }
            sum += noise.fbm_fine(here.map(|c| c + 2.19), 1, f64::from(radius_m / wave_m), 2.0, 0.5) * amp * seen;
        }
        for octave in &mut octaves {
            let seen = shown(radius_m / freq);
            if seen <= 0.0 {
                break;
            }
            *octave = noise.fbm_fine(d, 1, f64::from(freq), 2.0, 0.5) * seen;
            sum += *octave * amp;
            amp *= 0.62;
            freq *= PATCH_STEP;
        }
        out.patch = sum * 0.55;
        // The two finest waves that pixels show: ~6 & 14 pixels long
        let last = octaves.iter().rposition(|&o| o != 0.0).unwrap_or(0);
        out.ragged = [2.0 * octaves[last] + 1.5 * octaves[last.saturating_sub(1)], 1.5 * octaves[last.saturating_sub(1)] - 2.0 * octaves[last.saturating_sub(2)]];
        // Seeds fall near their parents & shade keeps the grass down: lone trees become groves.
        out.grove = lerp(0.25, 1.9, smoothstep(0.24, -0.20, 0.5 * octaves[2] + octaves[3] + 0.8 * octaves[4]));
        let n = self.climate(x, y);
        if n.trees + s.riparian > 0.03 {
            let wind = n.wind - Vec3::new(here[0] as f32, here[1] as f32, here[2] as f32) * n.wind.dot(Vec3::new(here[0] as f32, here[1] as f32, here[2] as f32));
            let wind = if wind.length_sq() > 1e-6 { wind.normalize() } else { Vec3::ZERO };
            let stand = woods::stand(here, &octaves, radius_m, pixel_m, wind, woods::fire(s.temp_c, n.humidity), self.lay(x, y).damp());
            (out.open, out.young) = (stand.open, stand.young);
        }
        out
    }

    /// Lie of the land at a pixel of the tile & its margin.
    #[inline]
    fn lay(&self, x: usize, y: usize) -> Lay {
        self.land.as_ref().map_or(Lay::default(), |l| l.at(self.first.0 + x as i32, self.first.1 + y as i32))
    }

    /// Biome at a pixel, on borders as ragged as the outline of woods.
    #[inline]
    fn biome(&self, x: usize, y: usize, spot: &Spot) -> Biome {
        let shift = |p: usize, by: f32| ((p as f32 + by.clamp(-1.0, 1.0) * 7.0).round().clamp(0.0, (self.pad - 1) as f32) as usize + STRIDE / 2) / STRIDE;
        let near = &self.nodes[shift(y, spot.ragged[1]) * self.side + shift(x, spot.ragged[0])];
        // The sea next door has no plants to lend.
        if near.biome == Biome::ShallowOcean { self.climate(x, y).biome } else { near.biome }
    }

    /// Climate at a pixel of the tile & its margin, blended but for the biome.
    #[inline]
    fn climate(&self, x: usize, y: usize) -> Node {
        let (cx, cy) = (x / STRIDE, y / STRIDE);
        let (fx, fy) = ((x % STRIDE) as f32 / STRIDE as f32, (y % STRIDE) as f32 / STRIDE as f32);
        let n = |i: usize, j: usize| &self.nodes[(cy + j) * self.side + cx + i];
        let mix = |f: fn(&Node) -> f32| lerp(lerp(f(n(0, 0)), f(n(1, 0)), fx), lerp(f(n(0, 1)), f(n(1, 1)), fx), fy);
        let near = n((fx > 0.5) as usize, (fy > 0.5) as usize);
        Node { trees: mix(|n| n.trees), grass: mix(|n| n.grass), humidity: mix(|n| n.humidity), ..*near }
    }

    /// Plants at a pixel of the texture.
    #[inline]
    pub fn at(&self, px: usize, py: usize, s: &SampledPoint) -> Cover {
        let (x, y) = (px + 1, py + 1);
        let n = self.climate(x, y);
        let spot = self.spots[y * self.pad + x];
        let own = s.hand.trees;
        let biome = self.biome(x, y, &spot);
        let biome = if own > 0.3 && flora_of(biome).open { planted(s.temp_c, n.humidity) } else { biome };
        let lay = self.lay(x, y);
        let favor = lay.favor(s.temp_c, n.humidity) * self.relief_seen * (1.0 - own.abs());
        // Trees gather along the water.
        let mild = smoothstep(-1.0, 6.0, s.temp_c);
        let bare = 1.0 - s.beach.share.max(0.85 * s.beach.clear);
        let trees = by_hand((n.trees + 0.35 * s.riparian * mild).min(0.97) * (1.0 - s.form.dune) * bare, own);
        // The relief decides first, chance next. Edges are sharp, but where trees reach their limits.
        let blur = 0.03 + 0.07 * smoothstep(4.0, 0.0, s.temp_c) + 0.04 * smoothstep(1.0, 0.5, n.humidity);
        let blur = blur.hypot(self.hidden);
        let scattered = |edge: f32| smoothstep(edge + blur, edge - blur, 0.95 * spot.patch) * smoothstep(0.02, 0.12, trees);
        let edge = (trees - 0.5) * 0.85 + favor;
        let wood = if flora_of(biome).open {
            // Woods of dry lands line rivers & fill damp ravines, and stop short where the grass burns.
            let gallery = smoothstep(0.30, 0.38, s.riparian + 0.30 * spot.patch + 0.70 * (-lay.rise - 0.22).max(0.0)) * mild * smoothstep(0.03, 0.25, trees);
            // Towards the forests next door, more & more woods stand in the grass: nothing changes at the border.
            gallery.max(scattered(edge - 0.60 * smoothstep(0.45, 0.18, trees)))
        } else {
            scattered(edge)
        };
        let wood = wood * (1.0 - 0.92 * spot.open) * by_hand(bare, own);
        let grove = spot.grove * (1.0 + 1.8 * favor).clamp(0.2, 1.6);
        // Woods planted in a desert are green all the same.
        let humidity = n.humidity.max(0.8 * own.max(s.hand.grass));
        Cover { trees, grass: by_hand(n.grass * bare, s.hand.grass), wood, patch: spot.patch, grove, open: spot.open, young: spot.young, lay, tones: climate_colors(s.temp_c, humidity), biome }
    }
}

/// Deterministic pseudo-random numbers in `[0, 1)` for one place.
struct Dice(u32);

impl Dice {
    fn new(face: u8, level: u8, x: u32, y: u32, salt: u32) -> Self {
        let v = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA6B) ^ (u32::from(face) * 64 + u32::from(level) + salt * 977).wrapping_mul(0xC2B2_AE35);
        Self(v ^ (v >> 15))
    }

    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let mut v = self.0;
        v = (v ^ (v >> 15)).wrapping_mul(v | 1);
        v ^= v.wrapping_add((v ^ (v >> 7)).wrapping_mul(v | 61));
        ((v ^ (v >> 14)) >> 8) as f32 / (1u32 << 24) as f32
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Item {
    order: u32,
    kind: Kind,
    bytes: [u8; ITEM],
}

/// Plants & stones of a tile: the number of items of each kind (u32), then the items, in random
/// order within a kind so that the first ones are an even sample of all.
pub fn scatter(
    level: u8,
    cover: &CoverGrid,
    samples: &[SampledPoint],
    pad: usize,
    heights: &[f32],
    pixel_m: f32,
    (face, tx, ty): (u8, u32, u32),
) -> Vec<u8> {
    let mut items: Vec<Item> = Vec::new();
    for (salt, n) in patches(level, pixel_m) {
        let found: Vec<Item> = (0..n * n)
            .into_par_iter()
            .filter_map(|k| {
                grow(level, cover, samples, pad, heights, pixel_m, (face, tx, ty), salt, n, k)
            })
            .collect();
        items.extend(found);
    }
    pack(items)
}

/// Salt & number per side of the patches of ground of a tile.
pub(crate) fn patches(level: u8, pixel_m: f32) -> [(u32, u32); 2] {
    let tile_m = pixel_m * (TILE_TEX_RES - 1) as f32;
    // One draw per patch of ground: trees & boulders on the coarse level, grass & stones on the other.
    let grids = if level > SCATTER_LEVELS[0] { [(0, 1.7), (1, 3.4)] } else { [(2, 7.5), (3, 11.0)] };
    grids.map(|(salt, step_m): (u32, f32)| (salt, ((tile_m / step_m) as u32).clamp(4, 96)))
}

pub(crate) fn pack(mut items: Vec<Item>) -> Vec<u8> {
    items.sort_unstable_by_key(|it| (it.kind as u8, it.order, it.bytes));
    let mut out = Vec::with_capacity(KINDS * 4 + items.len() * ITEM);
    for k in 0..KINDS {
        let count = items.iter().filter(|it| it.kind as usize == k).count() as u32;
        out.extend_from_slice(&count.to_le_bytes());
    }
    for it in &items {
        out.extend_from_slice(&it.bytes);
    }
    out
}

/// What stands on one of the `n * n` patches of ground of a tile.
#[allow(clippy::too_many_arguments)]
pub(crate) fn grow(level: u8, cover: &CoverGrid, samples: &[SampledPoint], pad: usize, heights: &[f32], pixel_m: f32, (face, tx, ty): (u8, u32, u32), salt: u32, n: u32, k: u32) -> Option<Item> {
    let mut dice = Dice::new(face, level, tx.wrapping_mul(n).wrapping_add(k % n), ty.wrapping_mul(n).wrapping_add(k / n), salt);
    let u = ((k % n) as f32 + dice.roll()) / n as f32;
    let v = ((k / n) as f32 + dice.roll()) / n as f32;
    let at = |t: f32| (t * (TILE_TEX_RES - 1) as f32).round() as usize;
    let (px, py) = (at(u), at(v));
    let i = (py + 1) * pad + px + 1;
    let s = &samples[i];
    // Dry ground only
    if s.elev_m <= 0.6 || s.water_kind != 0 || s.river > 0.05 || s.bed.depth_m > 0.0 || s.salt > 0.4 {
        return None;
    }
    // Steepest ground within a few steps: nothing hangs over the edge of a cliff.
    let slope = (samples[i + 1].elev_m - samples[i - 1].elev_m).hypot(samples[i + pad].elev_m - samples[i - pad].elev_m) / (2.0 * pixel_m);
    let slope = if salt == 2 { slope.max(mesh_slope(samples, pad, px, py, pixel_m, 1)).max(mesh_slope(samples, pad, px, py, pixel_m, 2)) } else { slope };
    let c = cover.at(px, py, s);
    // Nothing pierces deep snow but the largest stones, and trees planted by hand.
    let deep = Lie { steep: slope, lay: c.lay, ..Lie::default() }.mantle(s).snow * if salt == 2 { 1.0 - s.hand.trees.max(0.0) } else { 1.0 };
    if deep > 0.0 && dice.roll() < deep * if salt == 3 { 0.95 } else { 1.0 } {
        return None;
    }
    let (kind, size, color) = match salt {
        0 => blade(&c, s, slope, &mut dice)?,
        2 => tree(&c, s, slope, &mut dice)?,
        _ => stone(s, slope, salt == 1, &mut dice)?,
    };
    let mut bytes = [0u8; ITEM];
    bytes[0..2].copy_from_slice(&((u * 65535.0) as u16).to_le_bytes());
    bytes[2..4].copy_from_slice(&((v * 65535.0) as u16).to_le_bytes());
    bytes[4..8].copy_from_slice(&mesh_height(heights, u, v).to_le_bytes());
    bytes[8] = kind as u8;
    // 10 cm to 50 m, 2.5 % between steps
    bytes[9] = ((size / 0.1).log2() * 28.0).round().clamp(0.0, 255.0) as u8;
    bytes[10] = (dice.roll() * 255.0) as u8;
    if salt < 2 {
        // Woods stand on another level: small things carry how much of the ground is under trees, 20 m high.
        bytes[11] = 214;
        bytes[15] = (c.wood * 210.0) as u8;
    }
    let shade = if salt == 2 { 0.88 + 0.12 * dice.roll() } else { 0.82 + 0.36 * dice.roll() };
    bytes[12..15].copy_from_slice(&scale_rgb(color, shade));
    Some(Item { order: (dice.roll() * 1e9) as u32, kind, bytes })
}

/// Steepest way from a pixel to those 4 pixels away, `cells` times: a ledge on a wall is no place for a tree.
fn mesh_slope(samples: &[SampledPoint], pad: usize, px: usize, py: usize, pixel_m: f32, cells: usize) -> f32 {
    let cell = 4 * cells;
    let (x0, x1) = ((px + 1).saturating_sub(cell), (px + 1 + cell).min(pad - 1));
    let (y0, y1) = ((py + 1).saturating_sub(cell), (py + 1 + cell).min(pad - 1));
    let h = |x: usize, y: usize| samples[y * pad + x].elev_m;
    let mid = h(px + 1, py + 1);
    let reach = cell as f32 * pixel_m;
    [h(x0, py + 1), h(x1, py + 1), h(px + 1, y0), h(px + 1, y1), h(x0, y0), h(x1, y1), h(x0, y1), h(x1, y0)]
        .iter()
        .map(|o| (o - mid).abs() / reach)
        .fold(0.0, f32::max)
}

/// Height of the triangles that the browser draws.
fn mesh_height(heights: &[f32], u: f32, v: f32) -> f32 {
    let last = TILE_MESH_RES - 1;
    let (x, y) = (u * last as f32, v * last as f32);
    let (i, j) = ((x as usize).min(last - 1), (y as usize).min(last - 1));
    let (fx, fy) = (x - i as f32, y - j as f32);
    let h = |i: usize, j: usize| heights[j * TILE_MESH_RES + i];
    let (a, d) = (h(i, j), h(i + 1, j + 1));
    if fx > fy {
        let b = h(i + 1, j);
        a + (b - a) * fx + (d - b) * fy
    } else {
        let c = h(i, j + 1);
        a + (d - c) * fx + (c - a) * fy
    }
}

fn tree(c: &Cover, s: &SampledPoint, slope: f32, dice: &mut Dice) -> Option<(Kind, f32, [u8; 3])> {
    let f = flora_of(c.biome);
    // Roots hold on hillsides, not on walls.
    let hold = (1.0 - smoothstep(0.34, 0.54, slope)) * (1.0 - smoothstep(0.02, 0.15, s.form.cliff)) * (1.0 - s.form.dune) * (1.0 - s.bed.strand) * (1.0 - 0.85 * s.form.dome.max(s.form.hoodoo)) * (1.0 - smoothstep(0.02, 0.85, s.beach.clear)) * (s.beach.share < 0.05) as u8 as f32 * (s.coast.strand < 0.3) as u8 as f32;
    if hold <= 0.0 {
        return None;
    }
    // Leaves vary a little from tree to tree; the shapes carry their own colors.
    let shade = |dice: &mut Dice| {
        let (warm, cool) = (dice.roll(), dice.roll());
        [205.0 + 45.0 * warm, 212.0 + 28.0 * cool, 190.0 + 40.0 * warm.min(cool)].map(|v: f32| v as u8)
    };
    let size = |kind: Kind, dice: &mut Dice| {
        let (low, high) = kind.height_m();
        // Trees grow smaller towards the limit of their climate.
        let hardy = if lone_plants(c.biome) > 0.0 { 1.0 } else { smoothstep(0.05, 0.6, c.trees) };
        // Trees of a young stand are all small; at the edge of woods, they stay low & bushy.
        let grown = lerp(1.0, 0.45, c.young) * if f.open { 1.0 } else { lerp(0.72, 1.0, c.wood) };
        lerp(low, high, dice.roll().powf(1.4)) * lerp(0.55, 1.0, hardy) * grown
    };
    // Palms behind tropical beaches, never on the sand
    if s.sea > 0.03 && s.elev_m < 9.0 && s.temp_c > 21.5 && s.moisture > 0.3 && s.elev_m > 1.0 {
        return (dice.roll() < 0.16 * hold).then(|| (Kind::CoconutPalm, size(Kind::CoconutPalm, dice), shade(dice)));
    }
    // Dense inside woods, a few lone trees in meadows
    let lone = if f.open { (0.26 * c.trees + lone_plants(c.biome)) * c.grove } else { 0.03 * c.trees };
    let chance = lerp(lone, lerp(0.76, 0.90, c.young), c.wood);
    if dice.roll() < chance * hold {
        let wet = s.riparian > 0.35 && dice.roll() < 0.7;
        // Kinds gather in stands, with strangers among them.
        let at = if dice.roll() < 0.5 { (c.patch * 3.7 + 7.5).fract() } else { dice.roll() };
        let mut kind = draw_tree(if wet { f.banks } else { f.trees }, c, at);
        // Broad leaves give way to needles as woods climb into the cold.
        if s.temp_c < 5.5 && matches!(kind, Kind::Oak | Kind::Maple | Kind::Beech) && dice.roll() < smoothstep(6.0, 1.5, s.temp_c) {
            kind = if dice.roll() < lerp(0.80, 0.30, c.young) { Kind::Spruce } else { Kind::Birch };
        }
        // The last ones before the bare heights creep along the ground, bent by wind & snow.
        let limit = smoothstep(3.5, 0.5, s.temp_c) * smoothstep(0.50, 0.15, c.trees) * (1.0 - 0.6 * c.wood);
        if !f.open && dice.roll() < limit {
            kind = Kind::MountainPine;
        }
        return Some((kind, size(kind, dice), shade(dice)));
    }
    // Bushes thrive in the light of edges & clearings.
    let edge = 4.0 * c.wood * (1.0 - c.wood) * smoothstep(0.05, 0.30, c.trees);
    let bushes = (f.bushy * (1.0 + 1.5 * c.open) + 0.45 * edge).min(1.0) * (c.grass + 0.6 * c.trees).min(1.0) * hold;
    (dice.roll() < 0.6 * bushes).then(|| {
        let kind = draw(f.shrubs, dice.roll());
        (kind, size(kind, dice), shade(dice))
    })
}

fn blade(c: &Cover, s: &SampledPoint, slope: f32, dice: &mut Dice) -> Option<(Kind, f32, [u8; 3])> {
    let f = flora_of(c.biome);
    let chance = (1.1 * c.grass + 0.25 * c.trees) * (1.0 - smoothstep(0.5, 0.9, slope)) * (1.0 - s.micro.stone) * (1.0 - s.bed.strand) * (1.0 - 0.6 * c.wood) * (1.0 - s.form.cliff) * (1.0 - smoothstep(0.35, 0.9, s.beach.share)) * (1.0 - smoothstep(0.3, 0.9, s.coast.strand));
    if dice.roll() > chance {
        return undergrowth(c, &f, slope, dice);
    }
    if dice.roll() < f.flowers * (1.0 - c.wood) {
        const PETALS: [[u8; 3]; 5] = [[246, 240, 232], [244, 206, 62], [206, 78, 92], [150, 110, 206], [236, 150, 190]];
        return Some((Kind::Flower, lerp(0.35, 0.7, dice.roll()), PETALS[(dice.roll() * 5.0) as usize % 5]));
    }
    let tall = if c.biome == Biome::Savanna { 1.5 } else { 0.8 };
    Some((Kind::Grass, tall * lerp(0.5, 1.1, dice.roll()), lerp_rgb(c.tones.1, c.tones.0, 0.35 * dice.roll())))
}

/// Ferns, seedlings & low bushes in the half-light of woods, thicker where these are open or damp.
fn undergrowth(c: &Cover, f: &Flora, slope: f32, dice: &mut Dice) -> Option<(Kind, f32, [u8; 3])> {
    let light = (1.0 + c.open + 0.6 * c.lay.damp()) * smoothstep(-0.55, 0.35, c.patch);
    let chance = c.wood * (0.06 + 0.35 * f.bushy) * light * (1.0 - smoothstep(0.5, 0.8, slope));
    if dice.roll() > chance {
        return None;
    }
    let kind = draw(f.shrubs, dice.roll());
    let (low, high) = kind.height_m();
    let tint = [212.0 + 30.0 * dice.roll(), 218.0 + 22.0 * dice.roll(), 200.0 + 25.0 * dice.roll()].map(|v: f32| v as u8);
    Some((kind, lerp(0.45 * low, 0.65 * high, dice.roll().powi(2)), tint))
}

/// Blocks fallen from walls, boulders of granite, erratics left by glaciers.
fn stone(s: &SampledPoint, slope: f32, small: bool, dice: &mut Dice) -> Option<(Kind, f32, [u8; 3])> {
    let rock = s.rock.bedrock();
    let info = rock.info();
    // No stone lies on sand; shingle is far too small to stand out, but for a few boulders.
    if s.form.dune.max(s.beach.share * (1.0 - smoothstep(0.4, 0.6, s.beach.shingle))) > 0.3 {
        return None;
    }
    // Nothing rests on ground steeper than a pile of blocks.
    if slope > 0.95 {
        return None;
    }
    let hard = smoothstep(2.2, 0.6, info.erodibility);
    let scree = smoothstep(0.30, 0.6, slope) * (1.0 - smoothstep(0.7, 0.95, slope));
    let bare = 1.0 - smoothstep(0.12, 0.40, s.moisture);
    let erratic = 0.12 * s.glacial;
    let tor = 1.2 * s.form.dome;
    let chance = (0.015 + 0.40 * scree + 0.10 * bare + erratic + tor + 0.35 * s.micro.stone + 0.4 * s.bed.strand) * (0.25 + 0.75 * hard);
    if dice.roll() > by_hand(chance * if small { 1.0 } else { 0.55 }, if s.hand.rocks > 0.0 { 0.4 * s.hand.rocks } else { s.hand.rocks }) {
        return None;
    }
    let size = if small { lerp(0.25, 1.1, dice.roll().powi(2)) } else { lerp(1.2, 3.5 + 4.0 * hard.min(scree + tor + s.glacial), dice.roll().powi(3)) };
    // Granite weathers into balls, lava breaks into prisms, beds into slabs.
    let kind = match info.family {
        _ if s.bed.strand > 0.3 => Kind::Boulder,
        RockFamily::Plutonic => Kind::Boulder,
        RockFamily::Volcanic if matches!(rock, Rock::Basalt | Rock::Dolerite | Rock::Phonolite) && !small && slope > 0.35 => Kind::Column,
        RockFamily::Detrital if matches!(rock, Rock::Conglomerate) => Kind::Boulder,
        _ => Kind::Block,
    };
    let c = s.rock.face_color(4.0, 0.5, s.moisture, s.temp_c, &Default::default()).map(|v| v.clamp(0.0, 255.0) as u8);
    Some((kind, size, c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_of_trees_add_up() {
        for &b in Biome::ALL {
            let f = flora_of(b);
            for mix in [f.trees, f.banks, f.shrubs] {
                let total: f32 = mix.iter().map(|m| m.1).sum();
                assert!((total - 1.0).abs() < 1e-3, "{b:?}: {total}");
                assert!(mix.iter().all(|m| m.0.height_m().1 > m.0.height_m().0));
            }
        }
        let has = |b: Biome, k: Kind| flora_of(b).trees.iter().any(|t| t.0 == k);
        assert!(has(Biome::BorealForest, Kind::Spruce) && !has(Biome::BorealForest, Kind::Oak));
        assert!(has(Biome::Savanna, Kind::Baobab) && !has(Biome::TemperateForest, Kind::Acacia));
    }

    #[test]
    fn colors_change_little_by_little_with_the_climate() {
        for (t, h) in (0..40 * 60).map(|k| ((k % 40) as f32 - 10.0, (k / 40) as f32 * 0.05)) {
            let here = climate_colors(t, h);
            for next in [climate_colors(t + 1.0, h), climate_colors(t, h + 0.05)] {
                let apart = |a: [u8; 3], b: [u8; 3]| (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap();
                assert!(apart(here.0, next.0) <= 14 && apart(here.1, next.1) <= 14, "{t} deg C, {h}");
            }
        }
    }

    #[test]
    fn pioneers_come_first_and_damp_hollows_have_their_own_trees() {
        let mix = flora_of(Biome::TemperateForest).trees;
        let share = |young: f32, rise: f32, wanted: Kind| {
            let lay = Lay { rise, ..Lay::default() };
            let c = Cover { trees: 0.9, grass: 0.1, wood: 1.0, patch: 0.0, grove: 1.0, open: 0.0, young, lay, tones: climate_colors(10.0, 1.2), biome: Biome::TemperateForest };
            (0..1000).filter(|&k| draw_tree(mix, &c, (k as f32 + 0.5) / 1000.0) == wanted).count()
        };
        assert!(share(1.0, 0.0, Kind::Birch) > 3 * share(0.0, 0.0, Kind::Birch));
        assert!(share(0.0, 0.0, Kind::Beech) > 3 * share(1.0, 0.0, Kind::Beech));
        assert!(share(0.0, 0.8, Kind::Oak) > share(0.0, -0.8, Kind::Oak));
        assert!(share(0.0, -0.8, Kind::Maple) > share(0.0, 0.8, Kind::Maple));
    }

    #[test]
    fn trees_stand_on_the_drawn_triangles() {
        let mut h = vec![0.0f32; TILE_MESH_RES * TILE_MESH_RES];
        for (k, v) in h.iter_mut().enumerate() {
            *v = 2.0 * (k % TILE_MESH_RES) as f32 + 3.0 * (k / TILE_MESH_RES) as f32;
        }
        for (u, v) in [(0.0, 0.0), (1.0, 1.0), (0.31, 0.77), (0.77, 0.31)] {
            let want = (TILE_MESH_RES - 1) as f32 * (2.0 * u + 3.0 * v);
            assert!((mesh_height(&h, u, v) - want).abs() < 1e-3);
        }
    }
}
