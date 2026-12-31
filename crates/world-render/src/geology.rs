//! Landforms that geology & climate add to the relief: massifs and folds raised by plate
//! collisions, karst towers, mesas and dunes. Volcanoes are in [`crate::volcanoes`].
//!
//! [`uplift`] shapes the ground before erosion runs (see [`crate::terrain`]);
//! [`sculpt`] adds the forms that erosion at the scale of a pixel could not leave standing.

use world_core::hand::by_hand;
use world_core::math::{smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::{Suite, SUITES};
use world_sim::ranges::{raised_m, Lie};

/// What the simulation says of the ground at one point.
#[derive(Clone, Copy)]
pub struct Site {
    pub elev_m: f32,
    /// Membership of a high mountain chain, in `[0, 1]`.
    pub alpine: f32,
    /// How recent & active the collision is, in `[0, 1]`.
    pub young: f32,
    /// Distance to the front of the collision (km): folds run parallel to it.
    pub belt_km: f32,
    /// Smooth noise in about `[-0.5, 0.5]`: which rocks the region is made of.
    pub province: f32,
    /// Kinds of rock that make landforms of their own.
    pub ground: Terrane,
    /// Altitude of the reference level of the pile of rocks (m): its beds are parallel to it.
    pub top_m: f32,
    pub jitter: f32,
    /// How hilly the region is, in `[0, 1]`.
    pub rolling: f32,
    pub warp: Vec3,
    /// 1 where the relief is free, 0 on river beds, plains & shores of lakes.
    pub free: f32,
}

/// Relief raised by plate collisions before erosion, in meters around the regional altitude, without the waves up to
/// `held` that the cells of the simulation hold already.
pub fn uplift(noise: &Noise3D, dir: Vec3, site: &Site, nyquist: f32, held: f32) -> f32 {
    if site.free <= 0.0 {
        return 0.0;
    }
    let lie = Lie { elev_m: site.elev_m, alpine: site.alpine, young: site.young, belt_km: site.belt_km, jitter: site.jitter, rolling: site.rolling, warp: site.warp };
    let raised = raised_m(noise, dir, &lie, nyquist);
    (if held > 0.0 { raised - raised_m(noise, dir, &lie, held) } else { raised }) * site.free
}

/// How high crests stand above the rivers on both sides (m), at most, on cells of 10 km: each has a river of its own, as
/// high as its ground, so that nothing else tells crests from valleys.
pub fn crests(site: &Site) -> f32 {
    site.alpine * site.free * (0.36 * site.elev_m.min(2200.0) + 245.0) * (1.0 - 0.6 * smoothstep(4500.0, 6500.0, site.elev_m))
}

/// Shares of the rocks that weather in a way of their own, in `[0, 1]`.
#[derive(Clone, Copy, Default)]
pub struct Terrane {
    /// Limestone, dissolved by rain.
    pub carbonate: f32,
    /// Hard & soft beds lying flat.
    pub layered: f32,
    /// Granite & gneiss, which split into domes & boulders.
    pub crystalline: f32,
    /// Stacked lava flows.
    pub trap: f32,
    /// Ash & lava cut by dykes.
    pub ashy: f32,
    /// Clay, gypsum & salt.
    pub soft: f32,
}

impl Terrane {
    pub fn new(shares: &[f32; SUITES]) -> Self {
        let s = |k: Suite| shares[k as usize];
        Self {
            carbonate: s(Suite::CarbonatePlatform) + 0.45 * s(Suite::ChalkBasin) + 0.45 * s(Suite::FoldBelt),
            layered: s(Suite::SandstonePlatform) + s(Suite::EvaporiteBasin) + s(Suite::CoalBasin) + 0.6 * s(Suite::CarbonatePlatform),
            crystalline: s(Suite::Shield) + s(Suite::Batholith) + 0.4 * s(Suite::OldMassif),
            trap: s(Suite::FloodBasalt),
            ashy: s(Suite::VolcanicArc) + s(Suite::Rift),
            soft: s(Suite::EvaporiteBasin) + 0.5 * s(Suite::CoalBasin) + 0.3 * s(Suite::SandstonePlatform),
        }
    }
}

/// Special landforms at one point.
#[derive(Clone, Copy, Default)]
pub struct Sculpted {
    /// Height to add (m).
    pub lift_m: f32,
    /// Limestone towers, layered plateaus & sand seas, in `[0, 1]`.
    pub karst: f32,
    pub mesa: f32,
    pub dune: f32,
    /// Granite domes & piles of boulders.
    pub dome: f32,
    /// Stairs of lava flows.
    pub trap: f32,
    /// Fairy chimneys & pinnacles.
    pub hoodoo: f32,
    /// Bare gullies in clay.
    pub badland: f32,
    /// Hollows where limestone was dissolved or caved in.
    pub doline: f32,
    /// Walls of hard lava left standing by softer rocks.
    pub dyke: f32,
    /// Hills pushed up by rising salt.
    pub salt_dome: f32,
    /// Wall cut by the waves, and the ground a few steps around it.
    pub cliff: f32,
}

/// 1 well below `limit`, fading to 0 at `limit`.
#[inline]
pub(crate) fn band_fade(freq: f32, limit: f32) -> f32 {
    ((limit - freq) / (limit * 0.5)).clamp(0.0, 1.0)
}

/// Direction of the prevailing wind: trades, westerlies & polar easterlies.
fn prevailing_wind(dir: Vec3) -> Vec3 {
    let (east, north) = dir.tangent_basis();
    let lat = dir.y.clamp(-1.0, 1.0).asin();
    let zonal = -(lat.abs() * 6.0).cos();
    (east * zonal + north * (-0.45 * lat.signum())).normalize()
}

/// Karst towers of the humid tropics, mesas of layered deserts & dunes heaped by the wind.
/// `elev_m` is the eroded altitude, `slope` its steepness; `fine_dir` is `dir`, more precisely. `sanded` is the sand that
/// the brush brought or took away, from -1 to 1.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn sculpt(noise: &Noise3D, dir: Vec3, fine_dir: [f64; 3], site: &Site, elev_m: f32, slope: f32, temp_c: f32, moisture: f32, nyquist: f32, sanded: f32) -> Sculpted {
    let mut out = Sculpted::default();
    if site.free <= 0.0 {
        return out;
    }
    let lowland = 1.0 - smoothstep(0.15, 0.6, site.alpine);

    // Rain dissolves limestone from the cracks down: only isolated towers remain.
    let limestone = smoothstep(0.52, 0.75, site.ground.carbonate);
    let karst = limestone
        * smoothstep(15.0, 20.0, temp_c)
        // From ~1000 to 1550 mm of rain a year: drier limestone keeps its plateaus.
        * smoothstep(0.52, 0.64, moisture)
        * (1.0 - smoothstep(700.0, 1300.0, elev_m))
        * smoothstep(4.0, 25.0, elev_m)
        * lowland
        * site.free;
    const TOWERS: f32 = 8200.0;
    // Towers stand in clusters, with plains between them.
    let karst = if karst > 0.0 { karst * smoothstep(-0.10, 0.08, noise.fbm_band(dir + Vec3::new(5.5, 2.8, 7.9), 3, 210.0, 2.1, 0.5, nyquist)) } else { 0.0 };
    out.karst = karst;
    let seen = band_fade(TOWERS, nyquist * 0.5);
    if karst * seen > 0.0 {
        let n = rough_bumps(noise, fine_dir, TOWERS, 4, 2.3, 0.30, nyquist);
        let tall = 0.55 + 0.9 * noise.fbm_band(dir + Vec3::new(6.1, 0.4, 3.7), 2, 900.0, 2.1, 0.5, nyquist);
        // Walls near the vertical, then a rounded summit.
        let tower = ((n - 0.12) * 3.8).clamp(0.0, 1.0).powf(0.50);
        // 80 to 290 m, as around Guilin. The globe draws low relief 2 to 3 times too high.
        out.lift_m += karst * seen * tower * tall.clamp(0.35, 1.25) * 230.0;
    }

    let arid = (1.0 - smoothstep(0.20, 0.36, moisture)) * smoothstep(2.0, 9.0, temp_c);
    if arid > 0.0 {
        // Hard layers cap the softer ones: the ground descends in steps between flat benches.
        let mesa = arid
            * smoothstep(0.35, 0.60, site.ground.layered)
            * smoothstep(180.0, 420.0, elev_m)
            * (1.0 - 0.7 * site.alpine)
            * band_fade(1500.0, nyquist)
            * site.free;
        if mesa > 0.0 {
            const LAYER_M: f32 = 170.0;
            // Benches follow the beds.
            let h = elev_m - site.top_m + 46.0 * fine_band(noise, fine_dir, 4, 700.0, 2.2, 0.55, nyquist);
            let step = stairs(h, LAYER_M);
            out.mesa = mesa;
            out.lift_m += (step - h) * mesa;
        }
    }
    // Sand gathers in low flat basins; crests stand across the wind, steeper on the lee side.
    let sand = arid
        * smoothstep(0.02, 0.12, -site.province)
        * lowland
        * (1.0 - smoothstep(500.0, 1100.0, elev_m))
        * (1.0 - smoothstep(0.10, 0.30, slope))
        * smoothstep(5.0, 40.0, elev_m)
        * site.free;
    let sand = by_hand(sand, if sanded > 0.0 { sanded * site.free } else { sanded });
    if sand > 0.0 {
        let wind = prevailing_wind(dir);
        out.dune = sand;
        for (freq, height) in [(2600.0, 85.0), (11_000.0, 22.0), (60_000.0, 3.5)] {
            let seen = band_fade(freq, nyquist * 0.45);
            if seen > 0.0 {
                // The lattice of the wave repeats every 256 cells, 1 / (0.7 freq) wide: positions
                // are brought back near the origin, where single precision is fine enough.
                let cells = f64::from(freq) * 0.7;
                let [x, y, z] = fine_dir.map(|c| ((c * cells).rem_euclid(256.0) / cells) as f32);
                let (c, s, strength) = noise.directional_wave(Vec3::new(x, y, z), wind, freq);
                let crest = 0.5 + 0.5 * (c + 0.45 * s * c);
                out.lift_m += sand * seen * strength * height * crest * crest;
            }
        }
    }
    weather(noise, dir, fine_dir, site, elev_m, slope, temp_c, moisture, nyquist, &mut out);
    out
}

/// Ground descending in steps of `layer_m` between flat benches.
#[inline]
fn stairs(h: f32, layer_m: f32) -> f32 {
    let t = h / layer_m;
    (t.floor() + smoothstep(0.36, 0.64, t - t.floor())) * layer_m
}

/// As [`Noise3D::fbm_band`], in double precision: stairs would turn its rounding into a woven pattern.
#[inline]
pub fn fine_band(noise: &Noise3D, at: [f64; 3], octaves: u32, freq: f32, lacunarity: f32, gain: f32, nyquist: f32) -> f32 {
    let (mut sum, mut norm, mut f, mut amp) = (0.0f32, 0.0f32, freq, 1.0f32);
    for _ in 0..octaves {
        let seen = band_fade(f, nyquist);
        if seen > 0.0 {
            sum += noise.fbm_fine(at, 1, f64::from(f), 2.0, 0.5) * amp * seen;
        }
        norm += amp;
        amp *= gain;
        f *= lacunarity;
    }
    sum / norm
}

/// Bumps of a frequency & finer ones that fade in as pixels shrink. The large shape stays the same at
/// every level, so that tiles of different levels fit together.
#[inline]
fn rough_bumps(noise: &Noise3D, at: [f64; 3], freq: f32, octaves: u32, lacunarity: f32, gain: f32, nyquist: f32) -> f32 {
    let (mut sum, mut f, mut amp) = (0.0f32, freq, 1.0f32);
    for k in 0..octaves {
        let seen = if k == 0 { 1.0 } else { band_fade(f, nyquist) };
        if seen <= 0.0 {
            break;
        }
        sum += noise.fbm_fine(at, 1, f64::from(f), 2.0, 0.5) * amp * seen;
        amp *= gain;
        f *= lacunarity;
    }
    sum * 0.72
}

/// Landforms that each rock owes to the way it breaks, melts or crumbles.
fn weather(noise: &Noise3D, dir: Vec3, fine_dir: [f64; 3], site: &Site, elev_m: f32, slope: f32, temp_c: f32, moisture: f32, nyquist: f32, out: &mut Sculpted) {
    let g = &site.ground;
    let inland = smoothstep(4.0, 40.0, elev_m) * site.free * (1.0 - out.dune);
    if inland <= 0.0 {
        return;
    }
    let lowland = 1.0 - smoothstep(0.25, 0.75, site.alpine);
    // Such forms come in groups, a few dozen km apart.
    let group = |o: Vec3, freq: f32| smoothstep(0.02, 0.20, noise.fbm_band(dir + o, 2, freq, 2.1, 0.5, nyquist));
    // Bumps of a given size, with finer irregularities when pixels show them.
    let bumps = |freq: f32, salt: f64| {
        rough_bumps(noise, fine_dir.map(|c| c + salt), freq, 3, 2.3, 0.32, nyquist)
    };

    // Granite peels off in shells: bald domes stand over the plain, boulders pile up between joints.
    let granite = smoothstep(0.35, 0.65, g.crystalline) * inland;
    if granite > 0.0 {
        let field = granite * group(Vec3::new(3.3, 0.7, 5.9), 260.0) * (0.35 + 0.65 * lowland);
        let seen = band_fade(2600.0, nyquist * 0.5);
        if field * seen > 0.0 {
            // Rounded at the top, steep at the foot
            let t = ((bumps(2600.0, 0.31) - 0.13) * 2.9).clamp(0.0, 1.0);
            let dome = (1.0 - (1.0 - t).powf(2.4)) * field * seen;
            out.dome = dome;
            out.lift_m += dome * 250.0;
        }
        let seen = band_fade(80_000.0, nyquist * 0.5);
        if seen > 0.0 {
            let tor = ((bumps(80_000.0, 0.47) - 0.24) * 5.0).clamp(0.0, 1.0).sqrt() * granite * seen * (0.1 + 0.9 * lowland) * (0.3 + 0.7 * group(Vec3::new(8.2, 4.4, 1.1), 900.0));
            out.dome = out.dome.max(tor);
            out.lift_m += tor * 14.0;
        }
    }

    // Each lava flow resists, its crumbly top gives way.
    // Raised into high mountains, flows are broken & tilted: no stairs there.
    let trap = smoothstep(0.35, 0.60, g.trap) * inland * (1.0 - smoothstep(0.10, 0.45, site.alpine)) * smoothstep(60.0, 200.0, elev_m) * band_fade(6000.0, nyquist);
    if trap > 0.0 {
        const FLOW_M: f32 = 75.0;
        let h = elev_m - site.top_m + 24.0 * fine_band(noise, fine_dir, 3, 1500.0, 2.2, 0.5, nyquist);
        out.trap = trap;
        out.lift_m += (stairs(h, FLOW_M) - h) * trap * 0.9;
    }

    let dry = 1.0 - smoothstep(0.30, 0.48, moisture);
    let thawed = smoothstep(-2.0, 4.0, temp_c);
    // Ash & weak sandstone are carved into cones, each kept by a harder cap.
    let weak = smoothstep(0.35, 0.65, g.ashy.max(0.75 * g.layered)) * dry * thawed * inland;
    if weak > 0.0 {
        let seen = band_fade(62_000.0, nyquist * 0.5);
        let field = weak * group(Vec3::new(1.9, 7.3, 6.1), 420.0) * lowland * seen;
        if field > 0.0 {
            let spire = ((bumps(62_000.0, 0.83) - 0.17) * 5.0).clamp(0.0, 1.0);
            out.hoodoo = field * spire;
            out.lift_m += field * spire * 38.0;
        }
    }
    // Rare storms cut bare clay into a maze of gullies.
    let clay = smoothstep(0.25, 0.60, g.soft) * dry * thawed * inland * lowland;
    if clay > 0.0 {
        let field = clay * group(Vec3::new(6.7, 2.2, 9.4), 330.0) * band_fade(16_000.0, nyquist * 0.5);
        if field > 0.0 {
            let gully = 1.0 - (bumps(16_000.0, 1.21).abs() * 4.5).min(1.0);
            out.badland = field;
            out.lift_m -= field * gully * 34.0;
        }
    }
    if g.soft > 0.3 {
        // Salt is lighter than the rocks above, and flows up through them.
        let n = noise.fbm_band(dir + Vec3::new(4.8, 9.7, 2.6), 2, 800.0, 2.1, 0.4, nyquist);
        let dome = smoothstep(0.30, 0.48, n) * smoothstep(0.5, 0.8, g.soft) * inland * lowland;
        out.salt_dome = dome;
        out.lift_m += dome * 190.0;
    }

    // Rain sinks into limestone plateaus through funnels.
    let limestone = smoothstep(0.35, 0.60, g.carbonate) * smoothstep(0.26, 0.45, moisture) * thawed * inland * (1.0 - out.karst);
    if limestone > 0.0 {
        let seen = band_fade(21_000.0, nyquist * 0.5);
        let field = limestone * seen * (1.0 - smoothstep(0.12, 0.30, slope));
        if field > 0.0 {
            let pit = smoothstep(0.20, 0.42, bumps(21_000.0, 1.63));
            out.doline = field * pit;
            out.lift_m -= (field * pit * 26.0).min(0.6 * elev_m);
        }
    }

    // Lava that froze in cracks outlasts the rocks it crossed: where slopes are stripped bare, it stands out in low
    // broken ribs that taper off at both ends. On gentle ground, soil has buried it: no wall crosses a meadow.
    let bared = smoothstep(0.18, 0.45, slope);
    let cracked = smoothstep(0.40, 0.70, g.ashy) * inland * bared * band_fade(55_000.0, nyquist);
    if cracked > 0.0 {
        let line = noise.fbm_fine(fine_dir.map(|c| c + 2.17), 2, 700.0, 2.0, 0.25).abs();
        let rib = (1.0 - line / 0.0050).max(0.0);
        if rib > 0.0 {
            let swarm = group(Vec3::new(7.1, 7.7, 0.3), 1300.0);
            // Stretches of a few hundred meters, none as high as the next
            let left = smoothstep(0.0, 0.40, fine_band(noise, fine_dir.map(|c| c + 5.39), 3, 9000.0, 2.3, 0.5, nyquist));
            let wall = cracked * swarm * left;
            out.dyke = wall * smoothstep(0.0, 0.5, rib);
            out.lift_m += wall * smoothstep(0.0, 1.0, rib) * 9.0;
        }
    }
}
