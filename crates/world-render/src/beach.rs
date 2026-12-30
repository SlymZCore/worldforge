//! Beaches: where waves drop more sand or shingle than they take away.
//!
//! About a third of the ice-free shores of the Earth are sandy (Luijendijk et al. 2018). Headlands take the
//! brunt of the waves & stay rocky, bays between them keep their sand. Low coasts have long wide beaches,
//! bold ones small coves; mud & mangroves take over next to the large rivers of the tropics, and shingle
//! replaces sand in the cold & under cliffs. The face of a sandy beach rises by ~3 to 10 %, that of shingle by ~12 %.

use crate::lod::SampledPoint;
use crate::palette::{lerp_rgb, scale_rgb};
use world_core::math::{lerp, smoothstep};

/// What decides whether a shore has a beach.
pub struct Shore {
    /// > 0 on headlands, < 0 in bays: the noise that draws the coast, in about `[-0.5, 0.5]`.
    pub jut: f32,
    /// Sand brought along the coast, a noise in about `[-0.5, 0.5]`.
    pub drift: f32,
    /// How hilly the country is, how likely it is to end in a cliff & how soft its rocks are, in `[0, 1]`.
    pub rolling: f32,
    pub bold: f32,
    pub soft: f32,
    /// Mud of rivers in the sea (mg/l).
    pub mud_mg_l: f32,
    pub temp_c: f32,
    /// From 0 in deserts to 1.
    pub moisture: f32,
    /// Coral islet
    pub atoll: bool,
}

impl Shore {
    /// How much mud & mangroves take over, in `[0, 1]`.
    pub fn mangrove(&self) -> f32 {
        smoothstep(18.0, 24.0, self.temp_c) * smoothstep(8.0, 45.0, self.mud_mg_l) * smoothstep(0.25, 0.5, self.moisture)
    }

    /// Width of the beach (m), 0 where there is none.
    pub fn width_m(&self) -> f32 {
        let mangrove = self.mangrove();
        let score = 0.44 - 1.7 * self.jut + 1.2 * self.drift + 0.22 * (1.0 - self.rolling) + 0.12 * self.soft
            - 0.26 * self.bold
            - 0.7 * mangrove
            + if self.atoll { 0.5 } else { 0.0 };
        let kept = smoothstep(0.50, 0.95, score);
        if kept <= 0.0 {
            return 0.0;
        }
        // Wide where the land is low, narrow at the foot of hills; dry winds pile up more sand.
        let arid = 1.0 - smoothstep(0.12, 0.32, self.moisture);
        let widest = lerp(125.0, 60.0, self.rolling) * lerp(1.0, 0.45, self.bold) * (1.0 + 0.4 * arid);
        lerp(12.0, widest, kept) * smoothstep(0.0, 0.08, kept)
    }

    /// Share of shingle rather than sand, in `[0, 1]`.
    pub fn shingle(&self) -> f32 {
        let cold = smoothstep(7.0, 0.0, self.temp_c);
        (0.85 * cold + 0.75 * self.bold * (1.0 - 0.6 * smoothstep(14.0, 22.0, self.temp_c)) - 0.3 * self.soft - 0.6 * self.drift).clamp(0.0, 1.0)
    }
}

/// Beach at one pixel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Beach {
    /// Share of the pixel under sand or shingle.
    pub share: f32,
    /// 1 where no plant holds: the beach & a strip behind it, so that no crown hangs over the sand.
    pub clear: f32,
    pub wet: f32,
    pub shingle: f32,
}

/// Height of the beach (m) `away_m` from the water: a face up to the berm, then a nearly level strand. It starts at
/// the very level of the sea: any step there would follow the pixels instead of the shore.
pub fn profile_m(away_m: f32, shingle: f32) -> f32 {
    let (face, berm_m) = (lerp(0.07, 0.13, shingle), lerp(2.0, 3.0, shingle));
    berm_m * (1.0 - (-away_m * face / berm_m).exp()) + 0.006 * away_m
}

/// Depth of the sea (m) `away_m` off the shore: the hollow curve that waves give to a bed of sand (Bruun 1954,
/// Dean 1977), steeper off rocks.
pub fn bed_m(away_m: f32, crag: f32) -> f32 {
    let x = away_m.max(0.0);
    (0.085 * x).min(0.105 * x.powf(0.667)) * (1.0 + 1.3 * crag)
}

/// Beach `away_m` from the water, for pixels of `pixel_m`.
pub fn at(away_m: f32, width_m: f32, shingle: f32, pixel_m: f32) -> Beach {
    let there = smoothstep(5.0, 13.0, width_m);
    if there <= 0.0 {
        return Beach::default();
    }
    // Beaches stay visible as a thread until pixels are far wider than them.
    let drawn_m = width_m.max(0.7 * pixel_m);
    let seen = (width_m / drawn_m).max(smoothstep(450.0, 200.0, pixel_m));
    // Sand thins out under the grass over a third of the beach, without a line.
    let edge = (0.34 * width_m).clamp(8.0, 30.0).max(pixel_m);
    let share = smoothstep(drawn_m + 0.45 * edge, drawn_m - 0.55 * edge, away_m) * seen * there;
    Beach {
        share,
        clear: (smoothstep(width_m + 50.0, width_m + 6.0, away_m) * there).max(share),
        wet: smoothstep(13.0, 2.0, away_m) * smoothstep(14.0, 6.0, pixel_m),
        shingle,
    }
}

/// Color of the beach: sand of quartz, white coral or black lava, or gray shingle.
pub(crate) fn color(s: &SampledPoint) -> [u8; 3] {
    let warm = smoothstep(2.0, 20.0, s.temp_c);
    let sand = lerp_rgb([198, 184, 152], [233, 207, 154], warm);
    let sand = lerp_rgb(sand, [244, 231, 198], s.coast.lime);
    let sand = lerp_rgb(sand, [82, 76, 73], s.coast.lava);
    let stones = lerp_rgb([152, 147, 136], [92, 88, 86], s.coast.lava);
    scale_rgb(lerp_rgb(sand, stones, smoothstep(0.35, 0.65, s.beach.shingle)), 1.0 - 0.26 * s.beach.wet)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAY: Shore = Shore { jut: -0.2, drift: 0.05, rolling: 0.4, bold: 0.0, soft: 0.2, mud_mg_l: 0.0, temp_c: 18.0, moisture: 0.5, atoll: false };

    #[test]
    fn bays_have_beaches_and_headlands_have_none() {
        assert!(BAY.width_m() > 40.0);
        assert_eq!(Shore { jut: 0.2, ..BAY }.width_m(), 0.0);
        assert!(Shore { bold: 1.0, ..BAY }.width_m() < 0.6 * BAY.width_m());
        assert!(Shore { mud_mg_l: 80.0, temp_c: 27.0, ..BAY }.width_m() < 0.5 * BAY.width_m());
        assert!(Shore { temp_c: 0.0, ..BAY }.shingle() > 0.5 && BAY.shingle() < 0.2);
    }

    #[test]
    fn beaches_rise_gently_and_bear_no_plant() {
        for shingle in [0.0, 1.0] {
            for k in 0..100 {
                let rise = profile_m(k as f32 + 1.0, shingle) - profile_m(k as f32, shingle);
                assert!(rise > 0.0 && rise < 0.15);
            }
        }
        for pixel_m in [0.3, 2.4, 10.0] {
            let b = at(35.0, 60.0, 0.0, pixel_m);
            assert!(b.share > 0.99 && b.clear > 0.99);
            // Then plants come back little by little over the dunes.
            assert!(at(65.0, 60.0, 0.0, 2.4).clear > 0.99 && at(112.0, 60.0, 0.0, pixel_m).clear < 0.01);
            assert!((0.2..0.8).contains(&at(88.0, 60.0, 0.0, pixel_m).clear));
        }
    }
}
