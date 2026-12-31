//! What weather leaves on mountains: stains & scars of the rock, snow, scree & moraines.
//!
//! The rules only know slopes, hollows & the climate, whatever carved the relief. The map and the view from
//! space share them.

use crate::geology::band_fade;
use crate::lod::SampledPoint;
use crate::palette::{lerp_rgb, scale_rgb};
use crate::woods::Lay;
use world_core::hand::by_hand;
use world_core::math::{lerp, smoothstep};
use world_core::noise::{Noise3D, LANES};

/// Irregular patches of a place, each in about `[-1, 1]` and 0 on average. Those too small for the pixels are left out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Patches {
    /// Weathering of whole walls, from 3 km down to 100 m.
    pub zone: f32,
    /// Rust & dark crusts, on their own.
    pub rust: f32,
    /// Fallen slabs.
    pub scar: f32,
    /// Frayed edges, from 500 m down to 30 m.
    pub ragged: f32,
    /// Threads of water. Seen from above they are mere spots: walls draw them out downwards.
    pub streak: f32,
}

impl Patches {
    /// `at` is the direction of the point, `nyquist` the highest frequency that pixels can show.
    pub fn new(noise: &Noise3D, at: [f64; 3], radius_m: f32, nyquist: f32) -> Self {
        // Wavelengths (m) & weights
        const WIDE: [(f32, f32); LANES] =
            [(3100.0, 0.9), (1370.0, 0.8), (590.0, 0.62), (263.0, 0.45), (1730.0, 1.0), (610.0, 0.8), (205.0, 0.6), (330.0, 1.5)];
        const FINE: [(f32, f32); LANES] =
            [(470.0, 0.8), (199.0, 0.72), (83.0, 0.6), (35.0, 0.5), (49.0, 1.1), (21.0, 0.9), (118.0, 0.32), (92.0, 0.5)];
        if nyquist * WIDE[0].0 <= radius_m {
            return Self::default();
        }
        let waves = |bands: &[(f32, f32); LANES], salt: f64| {
            let freq = bands.map(|b| radius_m / b.0);
            let n = noise.sample_fine(at.map(|c| c + salt), &freq, LANES);
            std::array::from_fn::<f32, LANES, _>(|k| n[k] * bands[k].1 * band_fade(freq[k], nyquist))
        };
        let (w, f) = (waves(&WIDE, 0.83), waves(&FINE, 1.91));
        let fit = |v: f32| v.clamp(-1.0, 1.0);
        Self {
            zone: fit(w[0] + w[1] + w[2] + w[3] + f[6]),
            rust: fit(w[4] + w[5] + w[6] + f[6]),
            scar: fit(w[7] + f[7]),
            ragged: fit(f[0] + f[1] + f[2] + f[3]),
            streak: fit(f[4] + f[5]),
        }
    }

    /// Shift of the contacts between beds (m): they are ragged & broken, never ruled lines.
    pub fn stray_m(&self) -> f32 {
        34.0 * self.zone + 26.0 * self.ragged
    }
}

/// Lie of the ground at one pixel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lie {
    /// Rise over run. Wide pixels flatten the relief: this one makes up for it.
    pub steep: f32,
    /// Hollow (> 0) or ridge (< 0), as a change of slope per pixel.
    pub hollow: f32,
    /// The same over a few hundred meters.
    pub lay: Lay,
    pub patches: Patches,
}

/// What lies on the ground, in `[0, 1]`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mantle {
    pub bare: f32,
    pub scree: f32,
    pub snow: f32,
    /// Part of the snow that is old ice laid bare.
    pub ice: f32,
}

impl Lie {
    /// Slope that a pixel of this size would show, had it seen all of the relief.
    pub fn true_slope(steep: f32, pixel_m: f32) -> f32 {
        steep * (1.0 + 0.13 * (pixel_m / 20.0).max(1.0).log2())
    }

    /// 1 on crests, -1 at the bottom of ravines & couloirs.
    fn rise(&self) -> f32 {
        (self.lay.rise - 1.2 * self.hollow.clamp(-0.4, 0.4)).clamp(-1.0, 1.0)
    }

    pub fn mantle(&self, s: &SampledPoint) -> Mantle {
        let (p, rise) = (&self.patches, self.rise());
        let dry = 1.0 - smoothstep(0.15, 0.55, s.moisture);
        let frost = smoothstep(4.5, -1.0, s.temp_c);
        let poor = dry.max(frost * smoothstep(300.0, 1200.0, s.elev_m));

        // Hard rocks hold bare walls, soft ones keep a coat of soil. Grass stays on ledges & in hollows.
        let hold = 0.16 * (s.rock.blend(60.0).talus - 1.2).clamp(-0.8, 0.6);
        let edge = lerp(0.84, 0.76, poor) - hold - 0.18 * rise - 0.14 * p.ragged;
        let bare = smoothstep(edge - 0.07, edge + 0.11, self.steep);

        // Frost & drought break walls into stones, that rest at 30 to 37 degrees below them.
        let rest = smoothstep(0.40, 0.56, self.steep) * smoothstep(0.92, 0.76, self.steep);
        let gathers = smoothstep(0.30, -0.15, rise + 0.45 * p.ragged - 0.25 * p.scar);
        let broken = lerp(0.12, 1.0, poor) * smoothstep(0.1, 0.5, s.alpine.max(dry).max(frost));
        let scree = rest * gathers * broken * (1.0 - bare) * (1.0 - s.form.dune);

        let (snow, ice) = self.snow(s, rise);
        // Stones added by hand leave tufts between them; snow added by hand holds on anything but walls.
        let stony = if s.hand.rocks > 0.0 { (s.hand.rocks * (0.80 + 0.5 * p.ragged)).clamp(0.0, 1.0) } else { s.hand.rocks };
        let snowed = if s.hand.snow > 0.0 { s.hand.snow * (1.0 - 0.8 * smoothstep(0.9, 1.4, self.steep)) } else { s.hand.snow };
        Mantle { bare: by_hand(bare, stony), scree: scree * (1.0 + s.hand.rocks.min(0.0)), snow: by_hand(snow, snowed), ice }
    }

    /// Lasting snow. The colder, the steeper the ground that keeps it: near its limit it only lies in
    /// hollows & on shaded slopes, higher up it leaves nothing bare but walls & windy crests.
    fn snow(&self, s: &SampledPoint, rise: f32) -> (f32, f32) {
        let p = &self.patches;
        // Less melts under the clear air of mountains than on plains as cold.
        let limit_c = lerp(-4.5, 1.2, smoothstep(700.0, 1900.0, s.elev_m));
        let colder = limit_c - s.temp_c - 1.3 * self.lay.sun - 1.1 * rise;
        let cold = colder / 5.0 + 0.16 * p.ragged + 0.10 * p.zone;
        if cold <= -0.1 {
            return (0.0, 0.0);
        }
        let lies = smoothstep(-0.05, 0.12, cold);
        // Snow slides off at about 50 degrees; the wind packs it into couloirs & sweeps ridges.
        let steepest = lerp(0.42, 0.98, cold.min(1.0)) - 0.12 * self.lay.sun - 0.22 * rise + 0.13 * p.ragged;
        // It buries stones & small steps: the wider slope counts as much as that of the pixel.
        let steep = 0.5 * (self.steep + self.lay.slope.max(0.6 * self.steep));
        let snow = lies * smoothstep(steepest + 0.07, steepest - 0.07, steep);
        // Glaciers fill the valleys of high mountains; their lower end loses its snow.
        let ice = s.glacial * s.alpine * smoothstep(0.05, -0.35, rise) * smoothstep(0.9, 0.3, cold) * smoothstep(0.42, 0.25, self.steep);
        (snow, ice)
    }
}

/// Rubble is paler than the wall it fell from: its breaks are fresh. `streak` tells one rockfall from the next.
pub fn scree_color(rock: [u8; 3], streak: f32) -> [u8; 3] {
    scale_rgb(lerp_rgb(rock, [164, 157, 145], 0.55), 1.08 + 0.12 * streak)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(temp_c: f32, steep: f32, lay: Lay) -> Mantle {
        let s = SampledPoint { elev_m: 2600.0, temp_c, moisture: 0.5, alpine: 1.0, ..SampledPoint::default() };
        Lie { steep, lay: Lay { slope: steep, ..lay }, ..Lie::default() }.mantle(&s)
    }

    #[test]
    fn snow_lies_on_gentle_ground_and_leaves_walls_bare() {
        let flat = Lay::default();
        assert!(at(-6.0, 0.2, flat).snow > 0.95 && at(-6.0, 1.3, flat).snow < 0.01);
        assert!(at(6.0, 0.2, flat).snow == 0.0);
        // Near its limit, the shade & hollows keep it.
        let (shade, sun) = (Lay { sun: -0.8, ..flat }, Lay { sun: 0.8, ..flat });
        assert!(at(0.6, 0.35, shade).snow > at(0.6, 0.35, sun).snow + 0.5);
        let (couloir, crest) = (Lay { rise: -0.7, ..flat }, Lay { rise: 0.7, ..flat });
        assert!(at(-3.0, 0.85, couloir).snow > at(-3.0, 0.85, crest).snow + 0.5);
    }

    #[test]
    fn scree_rests_below_bare_walls() {
        let foot = Lay { rise: -0.4, ..Lay::default() };
        assert!(at(2.0, 0.64, foot).scree > 0.5 && at(2.0, 0.2, foot).scree < 0.01);
        let wall = at(2.0, 1.4, foot);
        assert!(wall.bare > 0.99 && wall.scree < 0.01);
    }
}
