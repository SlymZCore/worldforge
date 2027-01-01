//! Colors of the ground & the sea as a satellite sees them: dark woods, tawny grasslands, bare deserts
//! of the color of their rocks, and a nearly black ocean that only clears up over the shallows.
//!
//! The map of `lod.rs` is brighter & more legible; the browser goes from one to the other with distance.

use crate::beach;
use crate::strata::weathered;
use crate::flora::Woods;
use crate::geology::fine_band;
use crate::lod::SampledPoint;
use crate::mantle::{self, Mantle};
use crate::palette::{lerp_rgb, scale_rgb};
use world_core::hand::by_hand;
use world_core::math::{lerp, smoothstep};
use world_core::noise::Noise3D;

/// Finest level that carries these colors (~10 m per pixel): closer, the map takes over.
pub const LAST_LEVEL: u8 = 12;

const DEEP_SEA: [u8; 3] = [9, 24, 52];
const ICE: [u8; 3] = [232, 239, 245];

/// What the caller already knows about a pixel.
pub struct View {
    /// Light on the relief around 1, and slope squeezed into `[0, 1]`.
    pub shade: f32,
    pub slope: f32,
    pub hollow: f32,
    /// Color of the bare rock, and what lies on the ground.
    pub rock: [u8; 3],
    pub mantle: Mantle,
    /// Mud (mg/l) of rivers in the sea, and how well corals grow, in `[0, 1]`.
    pub mud_mg_l: f32,
    pub reef: f32,
    pub sea_ice: f32,
    /// Highest frequency that pixels can show.
    pub nyquist: f32,
    /// Woods, the same as on the map.
    pub woods: Woods,
}

fn sea(s: &SampledPoint, v: &View, patch: f32) -> [u8; 3] {
    let depth = -s.elev_m;
    // Plankton turns cold & coastal waters green; tropical ones are clear.
    let cold = 1.0 - smoothstep(8.0, 22.0, s.temp_c);
    let coastal = 1.0 - smoothstep(60.0, 1500.0, depth);
    let bloom = (0.25 + 0.55 * cold) * coastal + 0.22 * cold * (0.5 + patch);
    let open = lerp_rgb(DEEP_SEA, [16, 50, 62], bloom.clamp(0.0, 0.8));
    // Light goes down & back: the bottom fades within a few tens of meters.
    let clear_m = lerp(20.0, 8.0, cold);
    let bottom = lerp_rgb([112, 176, 162], [92, 122, 106], cold);
    let bottom = lerp_rgb(bottom, [92, 112, 84], (0.35 + 0.9 * patch).clamp(0.0, 1.0) * 0.5);
    let bottom = lerp_rgb(bottom, [122, 172, 158], 0.5 * v.reef);
    let halo = lerp_rgb(open, lerp_rgb([26, 124, 140], [26, 78, 88], cold), 0.85 * (-depth / (4.0 * clear_m)).exp());
    let c = lerp_rgb(halo, bottom, 0.85 * (-depth / clear_m).exp());
    // The sand of the shore shows through the last meters.
    let c = if s.coast.strand > 0.0 { lerp_rgb(c, scale_rgb(beach::color(s), 0.94), 0.8 * s.coast.sand * (-depth / 1.3).exp()) } else { c };
    // Plumes of silt off the mouths of rivers
    let mud = (v.mud_mg_l / 40.0).clamp(0.0, 1.0).sqrt() * (1.0 - smoothstep(20.0, 220.0, depth * (1.0 + 0.8 * patch)));
    let c = lerp_rgb(c, [112, 104, 74], 0.55 * mud);
    // The relief of the deep sea floor is only guessed.
    let c = scale_rgb(c, 1.0 + (v.shade - 1.0) * lerp(0.22, 0.5, (-depth / 30.0).exp()));
    lerp_rgb(c, scale_rgb(ICE, 0.94 + 0.10 * patch), v.sea_ice)
}

/// Color of a pixel seen from space. `at` is its direction, in double precision.
pub(crate) fn color(noise: &Noise3D, at: [f64; 3], s: &SampledPoint, v: &View) -> [u8; 3] {
    let shift = |o: [f64; 3]| [at[0] + o[0], at[1] + o[1], at[2] + o[2]];
    // Patches from ~90 km down to a few hundred meters
    let patch = fine_band(noise, shift([4.7, 1.3, 8.2]), 8, 70.0, 2.3, 0.74, v.nyquist) * 4.0;
    let patch = patch.clamp(-1.0, 1.0);
    let river = lerp_rgb([28, 46, 54], [98, 90, 64], s.plain * 0.7);
    if s.elev_m <= 0.0 {
        return lerp_rgb(sea(s, v, patch), river, 0.9 * s.fresh);
    }
    let (t, m) = (s.temp_c, s.moisture);
    if s.water_kind != 0 {
        let water = if s.salty { lerp_rgb([128, 150, 146], [70, 108, 112], s.lake_depth) } else { lerp_rgb([44, 62, 56], [14, 30, 44], s.lake_depth) };
        return lerp_rgb(water, ICE, smoothstep(0.5, -4.0, t));
    }

    // Bare ground takes the color of the rocks it comes from, reddened by the sun of deserts.
    let warm = smoothstep(4.0, 18.0, t);
    let rock = weathered(s.rock.blend(400.0).color).map(|c| c as u8);
    let dust = lerp_rgb([162, 150, 130], [230, 196, 146], warm);
    let mut c = lerp_rgb(dust, rock, lerp(0.38, 0.26, warm));
    c = scale_rgb(c, 1.0 + 0.16 * patch);
    let tundra = lerp_rgb([124, 116, 92], [92, 92, 62], smoothstep(0.15, 0.5, m));

    // Grass, then woods: they do not fade into each other but share the land in patches.
    let grass = lerp_rgb(lerp_rgb([166, 150, 104], [116, 126, 66], smoothstep(0.22, 0.55, m)), lerp_rgb([172, 148, 94], [112, 122, 56], smoothstep(0.22, 0.55, m)), warm);
    let grass = lerp_rgb(tundra, grass, smoothstep(0.0, 6.0, t));
    let grass = lerp_rgb(grass, scale_rgb(v.woods.meadow, 0.88), 0.75);
    c = lerp_rgb(c, scale_rgb(grass, 1.0 + 0.14 * patch), by_hand(smoothstep(0.20, 0.38, m + 0.06 * patch), s.hand.grass));
    // The colors of the map, but darker: from above, crowns hide their own shade.
    let woods = scale_rgb(v.woods.trees, 0.86);
    let trees = v.woods.canopy * (1.0 - smoothstep(0.55, 0.75, v.slope));
    let line = by_hand(1.0 - smoothstep(2300.0, 3100.0, s.elev_m + 250.0 * patch), s.hand.trees.max(0.0));
    c = lerp_rgb(c, scale_rgb(woods, 1.0 + 0.16 * patch), 0.94 * trees * line);
    // Woods follow water through dry land.
    if s.riparian > 0.15 && t > -1.0 {
        c = lerp_rgb(c, [50, 72, 40], 0.60 * smoothstep(0.15, 0.78, s.riparian) * smoothstep(-1.0, 8.0, t) * lerp(0.45, 1.0, v.woods.wood));
    }
    let mild = smoothstep(0.0, 6.0, t);
    c = lerp_rgb(c, [92, 100, 58], 0.35 * s.plain * mild);
    c = lerp_rgb(c, [58, 80, 46], 0.70 * s.delta * mild);
    c = lerp_rgb(c, [214, 178, 128], 0.85 * s.form.dune);
    c = lerp_rgb(c, [226, 220, 208], 0.92 * s.salt);

    // Bare rock, dulled by the air
    c = lerp_rgb(c, lerp_rgb(v.rock, [128, 122, 114], 0.25), v.mantle.bare * 0.85);
    c = lerp_rgb(c, mantle::scree_color(v.rock, 0.0), v.mantle.scree * 0.8);
    let vol = &s.volcano;
    c = lerp_rgb(c, [74, 68, 66], vol.fresh * 0.85);
    c = lerp_rgb(c, [38, 36, 37], vol.flow * 0.85);
    c = lerp_rgb(c, [104, 62, 48], vol.cinder * 0.65);
    c = lerp_rgb(c, [150, 144, 130], s.gravel * 0.7);
    // A thread of sand along the sea, lost in the pixels from afar
    c = lerp_rgb(c, scale_rgb(beach::color(s), 0.94), 0.95 * s.beach.share);

    c = lerp_rgb(c, lerp_rgb([240, 244, 249], ICE, v.mantle.ice), v.mantle.snow);

    // It takes the color of the sea little by little towards its mouth.
    let river = lerp_rgb(sea(&SampledPoint { elev_m: -2.0, ..*s }, v, patch), river, lerp(0.9 * s.fresh, 1.0, smoothstep(0.6, 1.0, s.fresh)));
    c = lerp_rgb(c, river, s.river * 0.9);
    // Slopes in the shade are lit by the sky.
    let light = v.shade * (1.0 - 0.45 * v.hollow.clamp(-0.28, 0.45));
    [0, 1, 2].map(|k| (f32::from(c[k]) * (1.0 + (light - 1.0) * [1.0, 0.94, 0.80][k])).clamp(0.0, 255.0) as u8)
}
