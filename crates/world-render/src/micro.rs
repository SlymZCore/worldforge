//! Ground seen from a few steps: hummocks, outcrops, boulders & river beds, down to ~1 m.
//!
//! Sizes are in meters, whatever the radius of the planet, and coordinates in double precision:
//! single precision only tells points ~0.5 m apart on a planet like the Earth.

use world_core::math::smoothstep;
use world_core::noise::Noise3D;

/// Wavelengths of the detail (m).
const WAVES_M: [f32; 6] = [41.0, 19.0, 8.7, 4.1, 1.9, 0.9];

#[derive(Clone, Copy, Debug, Default)]
pub struct Micro {
    /// Added to the ground (m).
    pub lift_m: f32,
    /// Bare stones, in `[0, 1]`.
    pub stone: f32,
    /// Shade of the grass & soil, in about `[-1, 1]`.
    pub tint: f32,
}

/// What shapes the detail of a place.
pub struct Place {
    pub pixel_m: f32,
    pub radius_m: f32,
    /// Slope of the ground (rise over run).
    pub slope: f32,
    /// How rocky the country is, in `[0, 1]`.
    pub rocky: f32,
    /// 1 on open ground, 0 in rivers & lakes.
    pub dry: f32,
}

/// Share of a wave that pixels of this size can show.
fn seen(wave_m: f32, pixel_m: f32) -> f32 {
    smoothstep(2.0, 5.0, wave_m / pixel_m)
}

fn wave(noise: &Noise3D, dir: [f64; 3], radius_m: f32, wave_m: f32, salt: f64) -> f32 {
    noise.fbm_fine(dir.map(|c| c + salt), 1, f64::from(radius_m) / f64::from(wave_m), 2.0, 0.5)
}

pub fn ground(noise: &Noise3D, dir: [f64; 3], place: &Place) -> Micro {
    let mut out = Micro::default();
    if seen(WAVES_M[0], place.pixel_m) <= 0.0 || place.dry <= 0.0 {
        return out;
    }
    let rock = place.rocky.max(smoothstep(0.45, 0.95, place.slope));
    // Snow & debris bury the crags of gentle slopes.
    let bare = 0.12 + 0.88 * smoothstep(0.35, 0.75, place.slope);
    let (mut soil, mut crag, mut tint) = (0.0f32, 0.0f32, 0.0f32);
    for (k, &w) in WAVES_M.iter().enumerate() {
        let seen = seen(w, place.pixel_m);
        if seen <= 0.0 {
            break;
        }
        let n = wave(noise, dir, place.radius_m, w, 0.13 * (k + 1) as f64) * seen;
        soil += n * 0.065 * w.powf(0.85);
        // Joints split the rock into blocks with sharp edges.
        crag += (0.32 * seen - n.abs()) * 0.17 * w * bare;
        tint += n * if k < 2 { 0.5 } else { 0.8 };
    }
    // Loose boulders, more of them under steep walls.
    let mut boulders = 0.0f32;
    for (w, height, salt) in [(7.0f32, 1.5f32, 2.7), (3.1, 0.7, 3.9)] {
        let seen = seen(w, place.pixel_m);
        if seen > 0.0 {
            let n = wave(noise, dir, place.radius_m, w, salt);
            let rare = 0.70 - 0.42 * rock;
            boulders = boulders.max(smoothstep(rare, rare + 0.16, n) * seen * height);
        }
    }
    out.lift_m = ((soil * (1.0 - 0.6 * rock) + crag * rock).clamp(-6.0, 6.0) + boulders) * place.dry;
    out.stone = (smoothstep(0.1, 0.5, boulders)).max(rock * smoothstep(-0.3, 0.5, crag)) * place.dry;
    out.tint = tint.clamp(-1.0, 1.0);
    out
}

/// Low hills of plains: wavelength & height of each size (m).
const HILLS_M: [(f32, f32); 5] = [(2900.0, 7.0), (1250.0, 5.0), (540.0, 4.0), (240.0, 2.4), (110.0, 1.0)];

/// Hills of a few meters that rivers have cut through. `side_m` is the distance to the edge of the
/// corridor cleared by the closest river, `wade_m` to its water (positive inside).
///
/// Bends sweep the corridor from side to side: they leave low ground inside of them, and a steep
/// bank where they reach the hills.
pub fn hills(noise: &Noise3D, dir: [f64; 3], pixel_m: f32, radius_m: f32, side_m: f32, wade_m: f32, half_m: f32) -> f32 {
    let dry_m = -wade_m;
    if dry_m <= 0.0 {
        return 0.0;
    }
    let mut sum = 0.0f32;
    for (k, &(w, height)) in HILLS_M.iter().enumerate() {
        let seen = seen(w, pixel_m);
        if seen <= 0.0 {
            break;
        }
        sum += wave(noise, dir, radius_m, w, 0.21 * (k + 3) as f64) * height * seen;
    }
    // Broad hollows between rounded tops
    let above = sum + 2.5;
    let hill = 0.5 * (above + (above * above + 9.0).sqrt());
    // Brooks have not the strength to cut steep banks.
    let small = 1.0 - smoothstep(8.0, 45.0, half_m);
    let cleared = smoothstep(-20.0, 110.0 + 190.0 * small, side_m);
    let terrace = 0.4 + (0.30 - 0.20 * small) * hill;
    (hill * cleared + terrace * (1.0 - cleared)) * smoothstep(0.0, 34.0 + 50.0 * small, dry_m)
}

/// River bed under clear water & its banks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bed {
    /// Depth of the water (m), and stones that stand out of it, in `[0, 1]`.
    pub depth_m: f32,
    pub stone: f32,
    /// Gravel & sand left along the water, in `[0, 1]`.
    pub strand: f32,
    /// White water, in `[0, 1]`.
    pub foam: f32,
}

/// `wade_m` is the distance to the bank, positive in the water; `half_m` the half-width there.
pub fn river_bed(noise: &Noise3D, dir: [f64; 3], place: &Place, wade_m: f32, half_m: f32) -> Bed {
    let mut out = Bed::default();
    let bank_m = 0.6 + 0.35 * half_m;
    let close = smoothstep(0.7, 2.5, half_m / place.pixel_m);
    if close <= 0.0 || wade_m < -2.0 * bank_m {
        return out;
    }
    let at = |w: f32, salt: f64| wave(noise, dir, place.radius_m, w, salt) * seen(w, place.pixel_m);
    let patch = wave(noise, dir, place.radius_m, (6.0 * half_m).clamp(6.0, 400.0), 5.3);
    if wade_m > 0.0 {
        // Depth D = 0.27 Q^0.3 in the middle, with pools & riffles along the course.
        let flow = (2.0 * half_m / 7.2).powi(2);
        let across = 1.0 - (1.0 - (wade_m / half_m).min(1.0)).powi(2);
        out.depth_m = 0.27 * flow.powf(0.3) * across * (1.0 + 0.8 * patch);
        let steep = smoothstep(0.03, 0.25, place.slope);
        let block = at(2.6, 6.1).max(at(1.3, 7.7));
        out.stone = smoothstep(0.55 - 0.25 * steep, 0.70 - 0.25 * steep, block) * (1.0 - smoothstep(0.7, 2.0, out.depth_m)) * close;
        out.foam = steep * smoothstep(0.15, 0.5, at(1.9, 8.3) + 0.2 * steep) * close;
    }
    let edge = bank_m * (1.0 + 1.1 * patch).max(0.15);
    out.strand = (1.0 - smoothstep(0.55 * edge, edge, -wade_m)) * close * (wade_m <= 0.0) as u8 as f32;
    out
}
