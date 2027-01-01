//! River courses drawn from the simulated drainage network.
//!
//! Every land cell passes its water to its receiver. A reach is the smooth curve a river follows
//! through one cell: it enters halfway from an upstream cell and leaves halfway to the receiver,
//! so consecutive reaches join seamlessly. Tributaries flow into the largest river of the cell, and
//! the rain of the cell itself reaches it through a tree of brooks (see `streams`).
//!
//! The bed is laid from the sea up to the sources, so that water can only go down: rivers cut
//! through the ground until their slope suits their flow, S ~ Q^-0.45 (Flint's law), which makes
//! them steep near the source and nearly flat downstream. Their width grows as the square root of
//! the flow, W = 7 sqrt(Q), and is drawn at its true scale. On gentle slopes they meander, with waves ~11 widths long, and leave oxbow lakes;
//! above the threshold S = 0.012 Q^-0.44 (Leopold & Wolman) they split into braids over gravel.
//!
//! Valleys keep the shape of what dug or filled them: narrow gorges, U-shaped glacial troughs that
//! the sea floods into fjords, flat alluvial plains, and deltas built out into the sea.
//! Only cold & hilly coasts have fjords, and no river digs the sea floor past its mouth: courses end
//! where they first meet the sea as it is drawn (see `mouths`).

use crate::erosion::{evaporation_capacity_mm, Drainage};
use crate::lakes::{down_rivers, up_rivers, up_rivers_f32, zeros, WaterBalance};
use crate::mouths::{Coast, Delta, Shore};
use crate::refine::BROAD_RAD;
use rayon::prelude::*;
use std::collections::HashMap;
use crate::streams::{Segments, Bank, Soil, Tree, SPACING};
use crate::tectonics::HEIGHTS;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use world_core::lanes::{Lanes, Number};
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::{Noise3D, LANES};
use world_core::state::precipitation_mm;
use world_core::{ClimateState, ElevationState, ErosionTraces, SphereMesh};

/// River sizes are the square root of the discharge, in steradians of catchment x runoff.
/// Below this one (~2 m3/s) a cell has no river of its own.
const SIZE_STREAM: f32 = 0.0012;
/// Smallest trickle whose valley counts: dry ones keep the shape of wetter ages.
const SIZE_DRY: f32 = 1.0e-5;
/// Brooks appear progressively between these sizes (1 to 6 m3/s).
/// The same on plains (2 to 9 m3/s).
const PLAIN_BROOK: (f32, f32) = (0.0013, 0.0027);
const SIZE_BROOK: (f32, f32) = (0.0009, 0.0022);
/// Half-width of the water in radians per unit of size. That is W = 7.2 sqrt(Q) meters for Q in
/// m3/s: 7 m for a brook of 1 m3/s, 160 m for 500 m3/s, 720 m for 10,000 m3/s.
const HALF_WIDTH: f32 = 0.00064;
/// Rivers fade out from the map between these half-widths, in pixels: seen from high above only
/// the largest ones remain, and each vanishes little by little towards its source.
const FADE: (f32, f32) = (0.012, 0.070);
/// Coarsest pixels that show brooks, in radians (~1.5 km).
const BROOK_PIXEL: f32 = 2.4e-4;
/// The same with cells so fine that each one has a brook of its own already: finer pixels show those in between.
pub fn brook_pixel(cell_rad: f32) -> f32 {
    if cell_rad < BROAD_RAD { 0.45 * BROOK_PIXEL } else { BROOK_PIXEL }
}
/// Coarsest pixels that show rills, in radians (~40 m), how far each is felt (~500 m), and the
/// slopes of the ravines they dig, in plains and among mountains.
pub const RILL_PIXEL: f32 = 6.3e-6;
const RILL_REACH: f32 = 8.0e-5;
/// Pixels finer than this (~8 m) need courses in double precision.
const EXACT_PIXEL: f32 = 1.2e-6;
const RAVINE_RISE: (f32, f32) = (0.34, 0.80);
/// Rain over what the air can evaporate: below the first value (steppes) no brook flows all
/// year long, above the second they all do. Deserts lie below 0.2.
const PERENNIAL: (f32, f32) = (0.50, 0.85);
/// Water that rivers from wetter lands lose while crossing a desert (m per year, over the cell).
const DESERT_LOSS_M: f32 = 0.090;
/// Share of their flow that rivers also lose there every ~60 km: only the largest get through.
const DESERT_SHARE: f32 = 0.14;
/// Half-width of the lakes that glaciers left in their valleys, behind the moraine of their front, in
/// radians (~1 to ~3 km); one suitable valley in four has one.
const POOL: (f32, f32) = (0.00016, 0.00046);
const POOL_SHARE: f32 = 0.26;
/// Shape of these lakes along a reach, from their head to their dam.
const POOL_SHAPE: [f32; PIECES + 1] = [0.0, 0.45, 0.80, 1.0, 1.0, 0.75, 0.0];
/// Order of the rivers that leave a cell after collecting its brooks, less one.
pub const CELL_ORDER: f32 = 3.0;
/// Rivers dig down & the slopes above crumble towards them: the ground rises from every bed up to
/// the crest halfway to the next river. Gentlest & steepest mean slopes of these valley sides, in
/// plains and among mountains (rise over run), and reach of a river, in radians (~10 km).
const VALLEY_RISE: ((f32, f32), (f32, f32)) = ((0.006, 0.075), (0.16, 0.68));
pub(crate) const VALLEY_REACH: f32 = 1.6e-3;
/// The same as far as a point may look around: one ring of cells.
fn valley_reach(cell_rad: f32) -> f32 {
    VALLEY_REACH.min(0.8 * cell_rad)
}
/// Orders that rivers have already won below ~60 km, where cells are finer.
fn fine_orders(cell_rad: f32) -> f32 {
    if cell_rad < BROAD_RAD { 2.0 } else { 0.0 }
}
/// Distance between springs in cells: about the same everywhere, though a fine cell must have one.
fn spring_spacing(cell_rad: f32) -> f32 {
    (SPACING * cell_rad.max(BROAD_RAD) / cell_rad).min(0.55)
}
/// Between the threads of rills, in distances between springs.
fn rill_spacing(cell_rad: f32) -> f32 {
    0.10 * (SPACING * cell_rad.max(BROAD_RAD)) / (spring_spacing(cell_rad) * cell_rad)
}
/// Valley sides of glaciers.
const TROUGH_RISE: f32 = 0.9;
/// Distance over which the relief of the hillsides above rivers grows (m).
const SPURS_M: f32 = 260.0;
/// Gaps between two rivers (m) below which the ground between them is worn down, and above which it is free.
const DIVIDE_M: (f32, f32) = (150.0, 1500.0);
/// Height above the country around that a river may have at most without its valley ending in a step (m).
const PERCH_M: f32 = 400.0;
/// Altitude beyond any relief (m).
const FAR_M: f32 = 30_000.0;
/// How deep brooks cut into the ground (m).
const BROOK_BITE_M: f32 = 9.0;
const PLAIN_BITE_M: f32 = 1.5;
/// How much wider river mouths get, where the tide comes in.
const FLARE: f32 = 1.6;
/// Length of a meander & of its swing, in channel widths.
const MEANDER_LENGTH: f32 = 11.0;
const MEANDER_SWING: f32 = 2.6;
/// Slope of a river of size 0.02 (~500 m3/s) whose bed is in balance.
const GRADED_SLOPE: f32 = 0.0008;
/// Valley half-width in radians, from small streams to large rivers (~4 to ~13 km).
const VALLEY: (f32, f32) = (0.0006, 0.0020);
/// Depth of fjords (m), that of the sill at their mouth where glaciers floated & lost their grip,
/// and how many cells inland the sea reaches.
const FJORD_DEPTH_M: f32 = 320.0;
const FJORD_SILL_M: f32 = 30.0;
const FJORD_CELLS: u8 = 2;
/// Half-width of fjords in radians, at their head & where they are deepest (~1.3 to ~3 km).
const FJORD: (f32, f32) = (0.00020, 0.00050);
/// Mildest coast (yearly mean, deg C) with fjords.
const FJORD_MAX_C: f32 = 8.0;
/// Deltas grow with rivers of at least this size, up to `DELTA_ADVANCE` cells into the sea (~6 to
/// ~17 km). Their arms part `DELTA_HEAD` cells before the former shore.
const SIZE_DELTA: f32 = 0.020;
const DELTA_ADVANCE: (f32, f32) = (0.10, 0.28);
const DELTA_HEAD: (f32, f32) = (0.16, 0.36);
/// Share of the large rivers whose silt outruns waves & tides; the others end in an estuary.
const DELTA_SHARE: f32 = 0.70;
/// Rivers this close to each other near the sea join, in cells.
const JOIN: f32 = 0.12;
/// The same for a river that already flows into another one, or right at the shore.
const TOUCH: f32 = 0.04;
/// Estuaries widen over this distance, in cells (~15 km), from the first of these sizes on.
const ESTUARY: f32 = 0.25;
const SIZE_ESTUARY: (f32, f32) = (0.006, 0.020);
/// Length of the last stretch where rivers mix with the sea & stop wandering, in channel widths, within these
/// limits, in cells.
const TIDAL_WIDTHS: f32 = 20.0;
const TIDAL: (f32, f32) = (0.012, 0.25);
/// How far their water is seen out at sea, in channel widths, within these limits, in cells.
const PLUME_WIDTHS: f32 = 4.0;
const PLUME: (f32, f32) = (0.008, 0.06);
/// Narrowest channel that counts for the length of meanders, in radians (~2 m).
const MIN_WIDTH: f32 = 3.0e-7;
/// Cosine of the angle between two rivers that meet (~60 degrees): side by side, their meanders would mingle.
const MEETING: f32 = 0.5;
/// Last stretch before a confluence where a river stops wandering, in widths of the larger one & of its own.
const CALM_WIDTHS: (f32, f32) = (9.0, 4.0);
/// Rivers from this flow on are wide enough for brooks to choose where to meet them.
const SIZE_WINDING: f32 = 0.0022;
/// Straight pieces per reach.
const PIECES: usize = 6;

#[derive(Clone, Copy, Debug)]
struct Station {
    pos: Vec3,
    size: f32,
    bed_m: f32,
    /// 1 inland; 0 past the river mouth, where the course must not create land.
    inland: f32,
    /// U-shaped glacial trough, in `[0, 1]`.
    glacial: f32,
    /// Flat plain of river sediment, in `[0, 1]`.
    plain: f32,
    /// Strahler order.
    order: f32,
    /// Phase of the meanders, counted from the mouth.
    phase: f32,
    /// How much the river meanders, and how much it splits into braids, in `[0, 1]`.
    sinuous: f32,
    braided: f32,
    /// 1 at a mouth widened by tides.
    flare: f32,
    /// Share of the year with water, in `[0, 1]`: dry valleys keep the shape of wetter ages.
    wet: f32,
    /// As `size`, for the water that really flows today: rivers are drawn from it, so that they start
    /// as trickles & grow with what joins them.
    flow: f32,
    /// Half-width of the lake that fills the valley, in radians.
    pool: f32,
    /// How far its water has mixed with the sea: 0 inland, 0.5 at the mouth, 1 where nothing is left of it.
    salt: f32,
    /// How freely it wanders: 1 almost everywhere, 0 where it flows into another river.
    loose: f32,
    /// Height that the ground there owes to the brush (m).
    lift_m: f32,
}

/// Way of one river through the last cell before the sea, as drawn.
struct Way {
    /// Cell it comes from, or none if it rises here.
    from: Option<usize>,
    line: Vec<Vec3>,
    /// The way it flows into, and where along it, in `[0, 1]`.
    joins: Option<(usize, f32)>,
    /// Open sea just beyond its mouth.
    beyond: Vec3,
}

#[derive(Clone, Debug)]
struct Reach {
    stations: [Station; PIECES + 1],
    bounds: Bounds,
}

#[derive(Clone, Copy, Debug)]
struct Bounds {
    /// Sphere around the whole curve, to skip distant reaches at little cost.
    mid: Vec3,
    radius: f32,
    /// Largest size & order along the reach.
    size: f32,
    order: f32,
}

/// Lowest & highest altitudes that the rivers around allow at a point (m).
#[derive(Clone, Copy, Debug)]
pub struct Walls {
    pub floor_m: f32,
    pub ceil_m: f32,
    /// How much they hold the ground, in `[0, 1]`: dry rivers of plains do not.
    pub grip: f32,
    /// How much of that also goes for raising low ground: less & less away from the river, so that
    /// one that flows above a plain runs on a gentle rise rather than on an embankment.
    pub lift: f32,
}

impl Walls {
    /// Brings the altitude `h` between the walls, without flattening what lies outside.
    #[inline(always)]
    pub fn hold(&self, h: f32) -> f32 {
        const LOW: f32 = 0.12;
        const HIGH: f32 = 0.25;
        let span = (self.ceil_m - self.floor_m).max(0.1);
        let t = (h - self.floor_m) / span;
        let low = LOW.min(30.0 / span);
        let mut grip = self.grip;
        let t = if t < low {
            grip *= self.lift;
            low * ((t - low) / low).exp()
        } else if t > 1.0 - HIGH {
            1.0 - HIGH * (-(t - 1.0 + HIGH) / HIGH).exp()
        } else {
            return h;
        };
        h + (self.floor_m + t * span - h) * grip
    }
}

impl Default for Walls {
    fn default() -> Self {
        Self { floor_m: -FAR_M, ceil_m: FAR_M, grip: 1.0, lift: 1.0 }
    }
}

/// Mean grip & lift of several rivers around a point: the closest ones count most.
fn shared(sides: &[Side], scale: f32) -> (f32, f32) {
    let (mut grip, mut lift, mut total) = (0.0f32, 0.0f32, 0.0f32);
    for s in sides {
        let w = 1.0 / (s.away / scale + 0.02).powi(3);
        grip += s.grip * w;
        lift += s.lift * w;
        total += w;
    }
    if total > 0.0 { (grip / total, lift / total) } else { (1.0, 1.0) }
}

/// How much the hillsides above rivers stand out, from -1 in ravines to 1 on spurs.
fn spurs(noise: &Noise3D, at: [f64; 3], radius_m: f32, nyquist: f32) -> f32 {
    let at = [at[0] + 6.1, at[1] + 2.7, at[2] + 9.3];
    let mut sum = 0.0;
    for (wide_m, height) in [(420.0f32, 0.9f32), (170.0, 0.7), (68.0, 0.45), (27.0, 0.25)] {
        let freq = radius_m / wide_m;
        let seen = if nyquist <= 0.0 { 0.0 } else { 1.0 - smoothstep(0.5 * nyquist, nyquist, freq) };
        if seen <= 0.0 {
            break;
        }
        sum += noise.fbm_fine(at, 1, f64::from(freq), 2.0, 0.5) * height * seen;
    }
    (1.5 * sum).clamp(-1.0, 1.0)
}

/// Highest ground between rivers close to each other (m): it goes down from one to the other, over a
/// divide all the lower as they are close. Both wear it down: no blade of rock stands between them.
fn divide_m(sides: &[Side], radius_m: f32, rise: f32) -> f32 {
    let mut top_m = FAR_M;
    for (k, a) in sides.iter().enumerate() {
        for b in &sides[..k] {
            let gap_m = (a.away + b.away) * radius_m;
            if gap_m >= DIVIDE_M.1 {
                continue;
            }
            // Only between them: the outer sides of both valleys are free.
            let facing = -a.from.dot(b.from) / (a.from.length() * b.from.length()).max(1e-16);
            if facing <= 0.0 {
                continue;
            }
            let t = a.away * radius_m / gap_m.max(1.0);
            let hump = 4.0 * t * (1.0 - t) * gap_m * rise * lerp(0.08, 0.5, smoothstep(DIVIDE_M.0, DIVIDE_M.1, gap_m));
            let over_m = lerp(a.over_m, b.over_m, t).max(0.0);
            top_m = top_m.min(lerp(a.bed_m, b.bed_m, t) + 2.0 + hump + over_m + 500.0 * (1.0 - smoothstep(0.0, 0.6, facing)));
        }
    }
    top_m
}

/// Slack given to the highest ground far from a river (m), so that its hold fades out before its reach ends.
fn beyond(away: f32, reach: f32, radius_m: f32) -> f32 {
    1.3 * (away - 0.6 * reach).max(0.0) * radius_m
}

/// How far the lowest ground allowed at a distance from a river sinks below the foot of its valley sides (m).
/// Beds may lie above the country around: it goes down from them in long gentle slopes, and is free again
/// before the reach of the river ends. `rise` is the slope of these sides.
fn sag(away: f32, reach: f32, radius_m: f32, rise: f32) -> f32 {
    const FROM: f32 = 0.25;
    let x = (away / reach - FROM).max(0.0) / (1.0 - FROM);
    x * x * (PERCH_M + rise * (1.0 - FROM) * reach * radius_m)
}

/// Rills of the ground that feeds one brook: a tree of threads less than 1 m wide at their source.
#[derive(Clone, Debug, Default)]
pub struct Rills {
    tree: Tree,
    rugged: f32,
    wet: f32,
}

/// Calls a function on the rills of a spring of a cell. They are lent rather than shared: threads
/// that all counted references to the same rills would spend their time waiting for each other.
pub type RillSource<'a> = &'a dyn Fn(u32, u16, &mut dyn FnMut(&Rills));

/// Point of the sphere in double precision, for distances of less than a meter.
#[derive(Clone, Copy)]
struct Spot {
    near: Vec3,
    fine: [f64; 3],
}

impl Spot {
    fn new(fine: [f64; 3], shift: Vec3) -> Self {
        let fine = [fine[0] + f64::from(shift.x), fine[1] + f64::from(shift.y), fine[2] + f64::from(shift.z)];
        Self { near: Vec3::new(fine[0] as f32, fine[1] as f32, fine[2] as f32), fine }
    }
}

/// One river seen from a point, for [`Walls`].
#[derive(Clone, Copy, Default)]
struct Side {
    away: f32,
    /// From the river to the point.
    from: Vec3,
    bed_m: f32,
    /// See `Walls`.
    grip: f32,
    lift: f32,
    floor_m: f32,
    ceil_m: f32,
    /// How much more the brush raised the ground at the point than along the river (m): the sides of the valley follow.
    over_m: f32,
}

/// Influence of nearby rivers on one point.
#[derive(Clone, Copy, Debug, Default)]
pub struct RiverSample {
    /// Water coverage of the pixel in `[0, 1]`.
    pub water: f32,
    /// Distance to the closest river, from 0 to 1 where none is felt any more. 0 too where pixels are too coarse
    /// to know all of them.
    pub afar: f32,
    /// 1 on the river axis, 0 outside its valley; scaled down for small streams.
    pub valley: f32,
    /// The same at full scale for all rivers, however large the pixels.
    pub inside: f32,
    /// 1 on the axis, fading much faster than `valley`: the gorge between two mountain flanks.
    pub gorge: f32,
    /// Altitude of the river bed, which only goes down towards the sea.
    pub bed_m: f32,
    /// The same, whatever the renderer makes of `bed_m`.
    pub graded_m: f32,
    /// Altitude of the bottom of the valley, which blends smoothly between neighboring rivers.
    pub valley_m: f32,
    pub inland: f32,
    /// How flat the valley floor is, as left by glaciers or by floods.
    pub glacial: f32,
    pub plain: f32,
    /// Marshy plain of a delta, in `[0, 1]`.
    pub delta: f32,
    /// Sea filled by its silt, from 0 at the edge to 1.
    pub built: f32,
    /// Strahler order of the river in this pixel (0 = none) for the hydrology map, where lines
    /// widen with it, and the coverage of that line.
    pub order: f32,
    pub line: f32,
    /// 1 where the ground is the river bed itself.
    pub channel: f32,
    /// 1 on the flat ground levelled by floods around the channel.
    pub floodplain: f32,
    /// As `valley`, for rivers large enough to change the vegetation around them.
    pub corridor: f32,
    /// As `floodplain` & `channel`, for rivers large enough to impose the altitude of their bed.
    /// Brooks follow the relief instead: their channel only cuts `bite_m` into it, their valley
    /// `dig_m`.
    pub firm: f32,
    pub walls: Walls,
    /// How flat the country is, in `[0, 1]`.
    pub flat: f32,
    /// As `walls`, from the rills.
    pub ravine: Walls,
    /// Water of a valley lake, in `[0, 1]`, its shore (1 at the waterline) & its level.
    pub pool: f32,
    pub pool_shore: f32,
    pub pool_m: f32,
    /// Water of rills, in `[0, 1]`.
    pub rill: f32,
    /// Distance to the bank (m), positive in the water, and half-width of the river there.
    pub wade_m: f32,
    /// Lowest altitude of the plain around large rivers (m): they never run above their banks, and
    /// the ground only goes down away from them on a gentle slope.
    pub shoulder_m: f32,
    /// Distance to the edge of the corridor that the closest river has cleared by wandering (m),
    /// negative inside.
    pub side_m: f32,
    pub half_m: f32,
    pub bite_m: f32,
    pub dig_m: f32,
    /// Green banks: as `floodplain`, but paler where they are thinner than a pixel.
    pub banks: f32,
    /// Bars of gravel between braids, and water left in abandoned meanders.
    pub gravel: f32,
    pub oxbow: f32,
    /// Size of the river whose water is here: the square root of its flow (see `flow_m3s`).
    pub size: f32,
    /// Share of river water that would be found here in the sea, in `[0, 1]`.
    pub fresh: f32,
    /// How far the water of the river here has mixed with the sea, from 0 inland to 0.5 at its mouth.
    pub salt: f32,
    /// The same for the rivers around, beside their water too, and for brooks as they come near the sea.
    pub tidal: f32,
}

/// Cross-section of a river at one point.
struct Channel {
    /// Distance to the axis of the closest thread of water, and its half-width.
    away: f32,
    half_width: f32,
    /// Half-width of the strip the river wanders in.
    belt: f32,
    gravel: f32,
    oxbow: f32,
    /// Half-width of the oxbow lake nearby & distance to its axis.
    crescent: f32,
    crescent_away: f32,
}

impl RiverSample {
    /// 1 where the water is that of a rill alone.
    pub fn rill_only(&self) -> f32 {
        (self.rill - self.water.max(self.oxbow)).clamp(0.0, 1.0)
    }
}

impl Channel {
    /// `lateral` is the signed distance to the axis of the valley.
    fn at(lateral: f32, s: &Station, half_width: f32, pixel_rad: f32, noise: f32, wander: bool) -> Self {
        use std::f32::consts::TAU;
        let width = 2.0 * half_width;
        let length = MEANDER_LENGTH * width.max(MIN_WIDTH);
        let mouth = half_width * (1.0 + FLARE * s.flare * s.flare);
        let mut out = Self { away: lateral.abs(), half_width: mouth, belt: 1.5 * width, gravel: 0.0, oxbow: 0.0, crescent: 0.0, crescent_away: 1.0 };
        // Bends finer than the picture would only blur the river.
        let seen = if wander { 1.0 - smoothstep(0.12, 0.40, pixel_rad / length) } else { 0.0 };
        if seen <= 0.0 {
            return out;
        }
        // Bends lean downstream; ample stretches alternate with nearly straight ones. The thread
        // always crosses the axis at multiples of PI (see `Reach::crossing`).
        let vigor = |phase: f32| 0.62 + 0.30 * (0.29 * phase + 1.0).sin() + 0.20 * (0.113 * phase).sin();
        let swing = |phase: f32| (phase + 0.18 * phase.sin()).sin() * vigor(phase);
        let distance = |phase: f32, reach: f32| {
            let x = reach * swing(phase);
            let steep = reach * (swing(phase + 0.05) - swing(phase - 0.05)) * 10.0 * TAU / length;
            (lateral - x).abs() / (1.0 + steep * steep).sqrt()
        };
        // It comes straight out of its mouth.
        let reach = seen * width * (0.35 + MEANDER_SWING * s.sinuous) * smoothstep(0.5, 0.25, s.salt) * s.loose;
        out.away = if lateral.abs() > 1.2 * reach + 3.0 * half_width + 4.0 * pixel_rad {
            lateral.abs() - 1.2 * reach
        } else {
            // Exact distance to the winding thread, whose bends swell into loops.
            const STEPS: usize = 22;
            const WINDOW: f32 = 3.0;
            let loops = 0.48 * seen * width * s.sinuous * smoothstep(0.5, 0.25, s.salt) * s.loose;
            let point = |k: usize| {
                let turn = WINDOW * (2.0 * k as f32 / STEPS as f32 - 1.0);
                let phase = s.phase + turn;
                (turn * length / TAU - loops * vigor(phase) * (2.0 * phase).sin(), reach * swing(phase) - lateral)
            };
            let mut a = point(0);
            let mut best = f32::MAX;
            for k in 1..=STEPS {
                let b = point(k);
                let d = (b.0 - a.0, b.1 - a.1);
                let t = (-(a.0 * d.0 + a.1 * d.1) / (d.0 * d.0 + d.1 * d.1).max(1e-24)).clamp(0.0, 1.0);
                let near = (a.0 + d.0 * t, a.1 + d.1 * t);
                best = best.min(near.0 * near.0 + near.1 * near.1);
                a = b;
            }
            best.sqrt()
        };
        out.half_width = mouth * (1.0 + 0.18 * noise);
        out.belt = 1.3 * reach + 1.5 * width;
        if s.braided > 0.0 && seen > 0.0 {
            let spread = seen * width * 2.4 * s.braided * s.loose;
            for k in 1..4 {
                let k = k as f32;
                let phase = s.phase * (0.55 + 0.17 * k) + 2.1 * k;
                out.away = out.away.min(distance(phase, spread) + half_width * (1.0 - s.braided));
            }
            out.half_width *= 1.0 - 0.5 * s.braided;
            out.belt = out.belt.max(1.4 * spread + width);
            out.gravel = s.braided * (1.0 - smoothstep(0.8 * spread, 1.3 * spread + width, lateral.abs()));
        }
        if s.sinuous * s.loose > 0.4 {
            // A bend cut off by a flood stays behind as a crescent-shaped lake.
            let old = s.phase + OXBOW_TURN;
            if has_oxbow(old) {
                // Silt has closed both ends: land lies between it & the river.
                let closed = smoothstep(1.6 * half_width, 3.2 * half_width, out.away);
                let crescent = 0.75 * half_width * smoothstep(0.45, 0.75, swing(old).abs()) * closed;
                let away = distance(old, reach * 1.5);
                (out.crescent, out.crescent_away) = (crescent, away);
                out.oxbow = ((crescent - away) / pixel_rad + 0.5).clamp(0.0, 1.0) * smoothstep(0.0, 1.0, crescent / pixel_rad);
            }
        }
        out
    }
}

/// Flow in m3/s of a discharge in steradians of catchment x m of runoff per year.
pub fn flow_m3s(discharge: f32, radius_km: f32) -> f32 {
    const SECONDS_PER_YEAR: f32 = 31_557_600.0;
    discharge * (radius_km * 1000.0).powi(2) / SECONDS_PER_YEAR
}

/// How mountainous the ground is drawn, in `[0, 1]`, from the uplift, the altitude and the largest
/// drop to a neighboring cell (m). High plateaus are flat: altitude alone makes no mountain.
pub fn ruggedness(uplift_m: f32, elev_m: f32, drop_m: f32) -> f32 {
    // High up, drops are only a share of what they were: ranges are as rugged there as elsewhere.
    let drop_m = drop_m * lerp(1.0, 1.0 / HEIGHTS.1, smoothstep(0.9 * HEIGHTS.0, 1.1 * HEIGHTS.0, elev_m));
    let raised = smoothstep(350.0, 1600.0, uplift_m) * (0.10 + 0.90 * smoothstep(80.0, 450.0, drop_m));
    let carved = smoothstep(950.0, 2400.0, elev_m) * 0.75 * smoothstep(250.0, 800.0, drop_m);
    raised.max(carved) * smoothstep(20.0, 600.0, elev_m)
}

/// Slope of a bed in balance with a river of this size, steeper where the rock resists.
fn graded_slope(size: f32, rugged: f32) -> f32 {
    GRADED_SLOPE * (size / 0.02).powf(-0.9) * (1.0 + 6.0 * rugged)
}

/// How far abandoned meanders lie from the bend of today (radians of phase).
const OXBOW_TURN: f32 = 2.3;

/// Whether the meander at this phase was cut off by a flood.
#[inline]
fn has_oxbow(phase: f32) -> bool {
    hash01((phase / std::f32::consts::PI).floor() as i32 as u32 ^ 0x5bd1) < 0.20
}

/// How much of a river shows for its size, from trickles to brooks.
fn presence(size: f32) -> f32 {
    smoothstep(SIZE_BROOK.0, SIZE_BROOK.1, size)
}

/// Share of the brooks of a cell that its river has met at `t` in `[0, 1]`.
fn gathered(t: f32) -> f32 {
    (1.8 * t).min(1.0)
}

/// Length of the stretch where a river of this size mixes with the sea (radians).
fn tidal_rad(size: f32, cell_rad: f32) -> f32 {
    (2.0 * HALF_WIDTH * size * TIDAL_WIDTHS).clamp(TIDAL.0 * cell_rad, TIDAL.1 * cell_rad.max(BROAD_RAD)).min(0.6 * cell_rad)
}

/// Turns of the meanders (radians) of a river of this size over a distance.
fn turns(run: f32, size: f32) -> f32 {
    std::f32::consts::TAU * run / (MEANDER_LENGTH * (2.0 * HALF_WIDTH * size).max(MIN_WIDTH))
}

/// Lays the river beds from the sea & closed lakes up to the sources, and sets the level at which
/// lakes are drawn. `rugged` is the [`ruggedness`] of each cell.
///
/// The altitude of a cell is a mean between summits & valleys: rivers run near the lowest ground.
pub fn grade_beds(mesh: &SphereMesh, h: &[f32], rugged: &[f32], water: &mut WaterBalance, radius_m: f32) -> Vec<f32> {
    // The finer the cells, the less they hide: relief grows as the square root of distances, more or less.
    let below = 0.66 * (mesh.avg_edge_rad / BROAD_RAD).min(1.0).powf(0.55);
    let (net, lakes) = (&water.drainage, &water.lakes);
    let surfaces: Vec<AtomicU32> = zeros(lakes.lakes.len());
    let bed = up_rivers_f32(net, &net.land(), 0.0, |i, downstream| {
        let r = net.receiver[i] as usize;
        let lake = lakes.lake_index(i);
        if let Some(level) = downstream.filter(|_| lake.is_some() && lakes.lake_index(r) == lake) {
            return level; // Still water: the whole lake lies at the level of its outlet, or of its bottom.
        }
        // Small rivers hang above the deep valleys of large ones.
        // On fine cells, each of the smallest streams has one of its own: as deep as the others, they would groove the land.
        let size = water.discharge[i].sqrt();
        let sunk = if mesh.avg_edge_rad < BROAD_RAD { lerp(0.10, 1.0, smoothstep(0.0010, 0.0085, size)) } else { lerp(0.50, 1.0, smoothstep(0.002, 0.012, size)) };
        let valley = h[i] * (1.0 - below * rugged[i] * sunk) - 4.0;
        let bed = if r == i {
            valley.max(1.0)
        } else {
            let next_m = downstream.unwrap_or(0.5);
            let run = (mesh.positions[i] - mesh.positions[r]).length() * radius_m;
            let size = water.discharge[i].sqrt().max(SIZE_STREAM);
            // Mountain streams stay steeper than balance: rock resists.
            let graded = next_m + graded_slope(size, rugged[i]) * run;
            // Large rivers saw through what rises on their way, within limits.
            let canyon = 15.0 + (0.03 + 0.12 * rugged[i]) * h[i];
            valley.min(graded.max(valley - canyon)).max(next_m + 0.5)
        };
        if let Some(k) = lake {
            surfaces[k].store(bed.to_bits(), Relaxed);
        }
        bed
    });
    water.lakes.lakes.iter_mut().zip(surfaces).for_each(|(lake, m)| lake.surface_m = f32::from_bits(m.into_inner()));
    bed
}

/// What `RiverNetwork::build` has worked out for each cell. The next network of the same world takes it again wherever
/// the brush has changed nothing.
pub struct Workings {
    /// Tells apart what the ground, then the rivers of each cell are made from.
    ground_of: Vec<u64>,
    river_of: Vec<u64>,
    ground: Vec<(f32, f32)>,
    /// Ways of the rivers that end in each cell, by cell
    ends: Vec<(usize, Arc<Vec<Vec<Reach>>>)>,
    /// Their deltas, and the cells of the rivers whose own were there before, around
    mouths: Vec<(Vec<usize>, Option<Arc<Mouth>>)>,
}

/// Delta of a river, its main course once there, its arms & the cells that it reaches.
type Mouth = (Delta, Vec<Reach>, Vec<Reach>, Vec<usize>);

/// Adds `v` to what tells something apart.
#[inline]
fn told(by: u64, v: u32) -> u64 {
    let by = (by ^ u64::from(v)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    by ^ (by >> 32)
}

/// How many rings of cells separate each cell from the closest of `from`, up to `most`.
fn rings_to(mesh: &SphereMesh, from: impl Iterator<Item = usize>, most: u8) -> Vec<u8> {
    let rings: Vec<AtomicU8> = (0..mesh.cell_count()).into_par_iter().map(|_| AtomicU8::new(u8::MAX)).collect();
    let free = |i: usize, ring: u8| rings[i].load(Relaxed) == u8::MAX && rings[i].swap(ring, Relaxed) == u8::MAX;
    let mut last: Vec<usize> = from.filter(|&i| free(i, 0)).collect();
    for ring in 1..=most {
        last = last.par_iter().flat_map_iter(|&i| mesh.neighbors_of(i)).map(|&nb| nb as usize).filter(|&nb| free(nb, ring)).collect();
    }
    rings.into_iter().map(AtomicU8::into_inner).collect()
}

#[derive(Clone, Debug)]
pub struct RiverNetwork {
    /// Downstream cell of each land cell (itself for the sea & closed lakes).
    pub receiver: Vec<u32>,
    /// Water carried by each land cell, in steradians of catchment x m of runoff per year.
    pub discharge: Vec<f32>,
    /// Strahler order of the river of each cell, 0 without one: sources are 1, and two rivers of
    /// the same order make one of the next.
    pub strahler: Vec<u8>,
    /// Last land cell of the path of each land cell: its river mouth or closed basin.
    pub basin: Vec<u32>,
    /// Share of each cell taken by an alluvial plain.
    pub plain: Vec<f32>,
    /// Cells whose valley is flooded by the sea.
    pub fjord: Vec<bool>,
    /// Number of lakes in the valleys of glaciers.
    pub pools: usize,
    /// Delta of each river mouth, on both sides of the shore.
    pub deltas: Vec<Delta>,
    delta_of: Vec<Vec<u32>>,
    /// Last land cells whose river ends in a delta.
    ends_in_delta: Vec<bool>,
    /// Main course of the last cell of rivers, down to the sea.
    last_courses: HashMap<u32, Vec<Vec3>>,
    /// Ground of the maps, which tells where rivers meet the sea.
    pub coast: Coast,
    /// Reaches of cell `i` are `reaches[offsets[i]..offsets[i + 1]]`.
    offsets: Vec<u32>,
    /// How many of them are the cell's own; the others cross it on their way to the sea.
    own: Vec<u8>,
    reaches: Vec<Reach>,
    /// What tells whether each reach matters somewhere, and its segments
    bounds: Vec<Bounds>,
    lines: Vec<Segments<8>>,
    /// Main rivers around cell `i`, for pixels wider than fine cells: `far[far_offsets[i]..far_offsets[i + 1]]`. Empty
    /// if cells are wide enough themselves.
    far_offsets: Vec<u32>,
    far: Vec<u32>,
    /// See `wetness`.
    wetness: Vec<f32>,
    /// 1 for land cells without any sea around, 0 for the others.
    landlocked: Vec<f32>,
    cell_rad: f32,
    radius_m: f32,
    /// For the brooks of each cell: water of its own rain, altitude, ruggedness, and the tree.
    local: Vec<f32>,
    /// Share of its own rain that each cell gives to its river.
    yields: Vec<f32>,
    /// 1 where it rains enough for the smallest rills to keep their water.
    soaked: Vec<f32>,
    /// 0 where rivers stay frozen under the snow, as drawn by the renderer.
    thawed: Vec<f32>,
    /// 1 on plains, 0 among hills & mountains.
    plains: Vec<f32>,
    /// Water really flowing on average, in the unit of `discharge`.
    perennial: Vec<f32>,
    ground_m: Vec<f32>,
    rugged: Vec<f32>,
    trees: Trees,
}

/// Brooks of each cell, once someone looks at them. Copies start without any.
#[derive(Debug)]
struct Trees(Vec<OnceLock<Box<Tree>>>);

impl Clone for Trees {
    fn clone(&self) -> Self {
        Self(vec![OnceLock::new(); self.0.len()])
    }
}

/// Share of the year with water in the brooks of a cell, from the water of its own rain & what it yields.
fn wetness(local: f32, yields: f32) -> f32 {
    smoothstep(0.0012, 0.0035, local.max(0.0).sqrt()) * yields
}

impl RiverNetwork {
    /// `former` is a network of the same world, but for what was changed by hand.
    pub fn build(
        mesh: &SphereMesh,
        coast: Coast,
        elev: &ElevationState,
        water: &WaterBalance,
        traces: &ErosionTraces,
        climate: &ClimateState,
        slope: &[f32],
        graded: &[f32],
        rugged: &[f32],
        radius_m: f32,
        former: Option<(&Self, &Workings)>,
    ) -> (Self, Workings) {
        let drainage = &water.drainage;
        let discharge: Vec<f32> = water.discharge.par_iter().copied().collect();
        let n = mesh.cell_count();
        let h = &elev.elevation_m;
        let cell_rad = mesh.avg_edge_rad;

        // Channels do not run through exact cell centers, which would reveal the mesh.
        let node: Vec<Vec3> = (0..n).into_par_iter().map(|i| node_of(mesh, i, drainage.receiver[i] as usize == i)).collect();
        let middle = |a: usize, b: usize| (node[a] + node[b]) * 0.5;

        let donors = Donors::of(mesh, drainage, |d| discharge[d].sqrt() > SIZE_DRY);
        let (land, awaited) = (drainage.land(), zeros::<AtomicU8>(n));

        let has_river = |i: usize| h[i] > 0.0 && discharge[i].sqrt() > SIZE_STREAM;
        let strahler = strahler_orders(mesh, drainage, &land, &awaited, has_river);
        let basin = up_rivers(drainage, &land, |i| i as u32, |i, downstream| downstream.unwrap_or(i as u32));
        let plain: Vec<f32> = (0..n)
            .into_par_iter()
            .map(|i| {
                if !has_river(i) {
                    return 0.0;
                }
                smoothstep(0.012, 0.030, discharge[i].sqrt())
                    * smoothstep(1.0, 15.0, traces.sediment_m[i])
                    * (1.0 - smoothstep(0.004, 0.014, slope[i]))
                    * (1.0 - traces.glacial[i])
            })
            .collect();

        // Fjords: glacial valleys of hilly coasts, dug below sea level from the shore inland.
        let fjord_cells = (f32::from(FJORD_CELLS) * cell_rad.max(BROAD_RAD) / cell_rad) as u8;
        let mut sea_reach = vec![0u8; n];
        let flooded = |i: usize| {
            let hilly = h[i] < 1800.0
                && mesh.neighbors_of(i).iter().any(|&nb| h[nb as usize] > 500.0)
                && water.lakes.lake_at(i).is_none();
            traces.glacial[i] > 0.35 && climate.temperature_c[i] < FJORD_MAX_C && hilly
        };
        let mouths = land.par_iter().map(|&c| c as usize).filter(|&i| h[drainage.receiver[i] as usize] <= 0.0 && flooded(i));
        let mut last: Vec<usize> = mouths.collect();
        for reach in (1..=fjord_cells).rev() {
            last.iter().for_each(|&i| sea_reach[i] = reach);
            last = last.iter().flat_map(|&i| drainage.donors(mesh, i)).filter(|&i| flooded(i)).collect();
        }
        let bed = |i: usize| match sea_reach[i] {
            0 => graded[i],
            // Shallower towards the head, and no deeper at the mouth than the sea floor in front.
            k => -FJORD_DEPTH_M * (k as f32 / fjord_cells as f32).powi(2),
        };
        let plain_at = |i: usize| plain[i];

        // Altitude of the river of each cell where it leaves it, and at its center. The means of cells ~60 km apart
        // lie far above the hollows that the maps draw: the bed comes down into them, as far as the next cell lets it.
        let to_map = |p: Vec3| drawn_at(cell_rad, &coast.meander, p, COURSE_NYQUIST);
        // Each point comes with a cell close to it. Where nobody needs to know, `None` stands for a high ground.
        let drawn_m = |points: &[Option<(Vec3, usize)>]| -> Vec<f32> {
            let (mut at, mut near): (Vec<Vec3>, Vec<usize>) = points.iter().flatten().copied().unzip();
            drawn_all(cell_rad, &coast.meander, &mut at, COURSE_NYQUIST);
            let mut ground_m = vec![0.0; at.len()];
            coast.grounds(mesh, &at, &mut near, &mut ground_m);
            let mut ground_m = ground_m.into_iter();
            points.iter().map(|p| p.and_then(|_| ground_m.next()).map_or(FAR_M, |m| m.max(1.0))).collect()
        };
        // The water of a lake keeps its level, and fjords are the sea itself.
        let still = |i: usize| water.lakes.lake_at(i).is_some() || sea_reach[i] > 0;
        let ground_of: Vec<u64> = (0..n).into_par_iter().map(|i| {
            // The drop is that of the region, and may come from further than the rings below.
            [h[i].to_bits(), coast.lift_m(i).to_bits(), coast.drop_m(i).to_bits(), drainage.receiver[i], still(i) as u32].into_iter().fold(0, told)
        }).collect();
        // Cells where the ground is not that of the former network, and how far the others are from them
        let moved = former.map(|(rivers, past)| {
            let balls = coast.hand.apart(&rivers.coast.hand);
            let under = |i: usize| balls.iter().any(|b| (mesh.positions[i] - b.0).length() < b.1 + 2.0 * cell_rad);
            let mut moved: Vec<bool> = (0..n).into_par_iter().map(|i| ground_of[i] != past.ground_of[i] || under(i)).collect();
            coast.pools.apart(&rivers.coast.pools, mesh).into_iter().for_each(|i| moved[i] = true);
            moved
        });
        let rings = moved.as_ref().map(|moved| rings_to(mesh, (0..n).filter(|&i| moved[i]), GROUND_RINGS));
        let mut ground = vec![(0.0f32, 0.0f32); n];
        ground.par_chunks_mut(BLOCK).enumerate().for_each(|(block, ground)| {
            let known = |i: usize| former.filter(|_| rings.as_ref().is_some_and(|r| r[i] == u8::MAX)).map(|(_, past)| past.ground[i]);
            let cells = || (block * BLOCK..n).take(ground.len());
            let points: Vec<Option<(Vec3, usize)>> = cells().flat_map(|i| {
                let r = drainage.receiver[i] as usize;
                let drawn = h[i] > 0.0 && !still(i) && known(i).is_none();
                [drawn.then(|| (node[i], i)), (drawn && r != i).then(|| (middle(i, r), i))]
            }).collect();
            let found: Vec<(f32, f32)> = drawn_m(&points).chunks(2).zip(cells()).map(|(m, i)| known(i).unwrap_or((m[0], m[1]))).collect();
            ground.copy_from_slice(&found);
        });
        let outlet_m = up_rivers_f32(drainage, &land, 1.0, |i, downstream| {
            let r = drainage.receiver[i] as usize;
            if r == i {
                return bed(i).min(ground[i].0);
            }
            let Some(next_m) = downstream else { return 1.0 };
            let mean = 0.5 * (bed(i) + bed(r));
            if still(i) || still(r) { mean } else { mean.min(ground[i].1).max(next_m) }
        });
        let halfway: Vec<f32> = (0..n).into_par_iter().map(|i| {
            if still(i) { return bed(i); }
            donors[i].iter().map(|&d| outlet_m[d as usize]).fold(bed(i).min(ground[i].0), f32::min).max(outlet_m[i])
        }).collect();

        // What a river carries today: the rain of humid lands, less what deserts drink on its way.
        let local: Vec<f32> = (0..n).into_par_iter().map(|i| {
            if h[i] > 0.0 { drainage.donors(mesh, i).fold(discharge[i], |left, d| left - discharge[d]) } else { discharge[i] }
        }).collect();

        let aridity: Vec<f32> = (0..n).into_par_iter().map(|i| precipitation_mm(climate.moisture[i]) / evaporation_capacity_mm(climate.temperature_c[i])).collect();
        let aridity = |i: usize| aridity[i];
        let humid: Vec<f32> = (0..n).into_par_iter().map(|i| smoothstep(PERENNIAL.0, PERENNIAL.1, aridity(i))).collect();
        let soaked: Vec<f32> = (0..n).into_par_iter().map(|i| smoothstep(1.1, 2.0, aridity(i))).collect();
        // What the sun takes back in each cell: a depth of water, and a share of the river.
        let steps = mesh.avg_edge_rad / 0.0094;
        let drunk = 1.0 - (1.0 - DESERT_SHARE).powf(steps);
        let losses = |i: usize| {
            let dry = 1.0 - smoothstep(0.20, 0.65, aridity(i));
            (DESERT_LOSS_M * mesh.areas[i] * dry, drunk * dry)
        };
        // Share of its own rain that each cell gives to its river.
        let yields: Vec<f32> = (0..n).into_par_iter().map(|i| {
            if h[i] <= 0.0 || land.is_empty() { return 0.0; }
            let (thirst, drunk) = losses(i);
            ((local[i].max(0.0) * humid[i] * (1.0 - drunk) - thirst) / local[i].max(1e-12)).clamp(0.0, 1.0)
        }).collect();
        let perennial: Vec<AtomicU32> = zeros(n);
        down_rivers(drainage, &land, &awaited, |i| {
            let (thirst, drunk) = losses(i);
            let brought = drainage.donors(mesh, i).rev().map(|d| f32::from_bits(perennial[d].load(Relaxed)));
            let water = brought.fold(local[i].max(0.0) * humid[i], |sum, w| sum + w);
            perennial[i].store((water * (1.0 - drunk) - thirst).clamp(0.0, discharge[i].max(0.0)).to_bits(), Relaxed);
        });
        let perennial: Vec<f32> = perennial.into_iter().map(|w| f32::from_bits(w.into_inner())).collect();
        let wet: Vec<f32> = (0..n)
            .into_par_iter()
            .map(|i| presence(perennial[i].sqrt()))
            .collect();

        // Shape of the channel: meanders are counted from the mouth, so that reaches join in phase.
        let length = |i: usize| (node[i] - node[drainage.receiver[i] as usize]).length();
        let phase = up_rivers_f32(drainage, &land, 0.0, |i, downstream| {
            let r = drainage.receiver[i] as usize;
            if r == i {
                return 0.0;
            }
            let today = |i: usize| perennial[i].sqrt().max(0.0015);
            let width = 2.0 * HALF_WIDTH * if h[r] > 0.0 { 0.5 * (today(i) + today(r)) } else { today(i) };
            downstream.unwrap_or(0.0) + turns(length(i), 0.5 * width / HALF_WIDTH)
        });
        let (sinuous, braided): (Vec<f32>, Vec<f32>) = (0..n).into_par_iter().map(|i| {
            let r = drainage.receiver[i] as usize;
            if r == i {
                return (0.0, 0.0);
            }
            let size = discharge[i].sqrt();
            let flow = (discharge[i] * radius_m * radius_m / 31_557_600.0).max(1.0);
            let fall = (bed(i) - bed(r).max(0.0)).max(0.0) / (length(i) * radius_m).max(1.0);
            // 1 at the threshold between meanders & braids.
            let steep = fall / (0.012 * flow.powf(-0.44));
            let braided = smoothstep(1.2, 3.0, steep)
                * (1.0 - smoothstep(10.0, 40.0, steep))
                * smoothstep(0.010, 0.018, size)
                * (1.0 - 0.8 * rugged[i]);
            ((1.0 - smoothstep(0.5, 2.0, steep)) * (1.0 - 0.7 * rugged[i]), braided)
        }).unzip();
        let shape = |a: usize, b: usize| {
            let b = if h[b] <= 0.0 { a } else { b };
            (0.5 * (sinuous[a] + sinuous[b]), 0.5 * (braided[a] + braided[b]))
        };
        let phase_between = |a: usize, b: usize| 0.5 * (phase[a] + phase[b]);
        let order_of = |i: usize| CELL_ORDER + strahler[i] as f32 - fine_orders(cell_rad);
        let traits = |i: usize| (traces.glacial[i], plain[i], order_of(i));

        // Halfway to the next cell the valley has the mean shape of both.
        let blend = |a: usize, b: usize| {
            if h[b] <= 0.0 { (traces.glacial[a], plain_at(a)) } else {
                (0.5 * (traces.glacial[a] + traces.glacial[b]), 0.5 * (plain_at(a) + plain_at(b)))
            }
        };
        // The river of cell `d` where it enters cell `i`.
        let entry = |d: usize, i: usize| {
            let (start_glacial, start_plain) = blend(d, i);
            let (start_sinuous, start_braided) = shape(d, i);
            Station {
                pos: middle(d, i),
                size: discharge[d].sqrt(),
                bed_m: outlet_m[d],
                inland: 1.0,
                glacial: start_glacial,
                plain: start_plain,
                order: order_of(d),
                phase: phase_between(d, i),
                sinuous: start_sinuous,
                braided: start_braided,
                flare: 0.0,
                wet: wet[d], flow: perennial[d].sqrt(), pool: 0.0, salt: 0.0, loose: 1.0, lift_m: 0.0,
            }
        };
        let source = |i: usize| Station {
            pos: node[i],
            size: 0.0,
            bed_m: halfway[i],
            inland: 1.0,
            glacial: traces.glacial[i],
            plain: plain[i],
            order: order_of(i),
            phase: phase[i],
            sinuous: sinuous[i],
            braided: 0.0,
            flare: 0.0,
            wet: wet[i], flow: 0.0, pool: 0.0, salt: 0.0, loose: 1.0, lift_m: 0.0,
        };
        // Rivers that flow into a cell: the one with the most water today, then the largest valley.
        let inflow_of = |i: usize| {
            let mut inflow: Vec<usize> = donors[i].iter().map(|&d| d as usize).collect();
            inflow.sort_by(|&a, &b| perennial[b].total_cmp(&perennial[a]).then(discharge[b].total_cmp(&discharge[a])).then(a.cmp(&b)));
            inflow
        };

        // The last cell before the sea: rivers go down to the shore as it is drawn & end there. Fjords
        // are the sea itself, which floods their valley.
        let ends_here = |i: usize| {
            let r = drainage.receiver[i] as usize;
            h[i] > 0.0 && r != i && h[r] <= 0.0 && sea_reach[i] == 0 && discharge[i].sqrt() > SIZE_DRY
        };
        let to_course = |p: Vec3| (p + bend(cell_rad, &coast.meander, p, None, COURSE_NYQUIST)).normalize();
        // Deltas keep their size, whatever that of cells.
        let unit = cell_rad.max(BROAD_RAD);
        let river_of: Vec<u64> = (0..n).into_par_iter().map(|i| {
            let of = [drainage.filled[i], discharge[i], outlet_m[i], halfway[i], perennial[i], phase[i], sinuous[i], braided[i], plain[i], rugged[i], climate.temperature_c[i], climate.moisture[i]];
            of.into_iter().map(f32::to_bits).chain([strahler[i].into(), sea_reach[i].into()]).fold(ground_of[i], told)
        }).collect();
        // Rings of cells around each one where nothing has changed, neither the ground nor the rivers
        let delta_rings = (f32::from(DELTA_RINGS) * unit / cell_rad).ceil() as u8;
        let calm = former.zip(moved).map(|((_, past), moved)| {
            rings_to(mesh, (0..n).filter(|&i| moved[i] || river_of[i] != past.river_of[i]), delta_rings)
        });
        // The former network, if it has the same within so many rings of a cell
        let same = |i: usize, rings: u8| former.filter(|_| calm.as_ref().is_some_and(|c| c[i] > rings));
        let former_end = |i: usize, rings: u8| same(i, rings).and_then(|(_, d)| Some((d, d.ends.binary_search_by_key(&i, |e| e.0).ok()?)));
        let last_cells: Vec<usize> = (0..n).into_par_iter().filter(|&i| ends_here(i)).collect();
        let ends: Vec<(usize, Arc<Vec<Vec<Reach>>>)> = last_cells
            .into_par_iter()
            // Each one takes long: threads share them a few at a time.
            .with_max_len(8)
            .map(|i| {
                if let Some((past, k)) = former_end(i, END_RINGS) {
                    return past.ends[k].clone();
                }
                let inflow = inflow_of(i);
                let ways = ways_down(&Shore::around(&coast, mesh, i), &inflow, &|from| match from {
                    Some(d) => {
                        let at = middle(d, i);
                        (to_map(at), (node[i] - node[d]).normalize())
                    }
                    None => (to_map(node[i]), Vec3::ZERO),
                }, cell_rad);
                let mut laid: Vec<Vec<Reach>> = Vec::new();
                let own = (discharge[i] - inflow.iter().map(|&d| discharge[d]).sum::<f32>()).max(0.0);
                let spring = perennial[i] - inflow.iter().map(|&d| perennial[d]).sum::<f32>();
                for (k, way) in ways.iter().enumerate() {
                    let start = way.from.map_or_else(|| source(i), |d| entry(d, i));
                    let len: f32 = way.line.windows(2).map(|w| (w[1] - w[0]).length()).sum();
                    let count = ((len / (0.30 * cell_rad)).ceil() as usize).clamp(1, 12);
                    let steps = count * PIECES;
                    let wide = smoothstep(SIZE_ESTUARY.0, SIZE_ESTUARY.1, start.flow);
                    let mut line = spread(&way.line, steps);
                    let mut calm = 0.0;
                    let trunk = way.joins.map(|(j, t)| {
                        // It turns towards the other one at a good angle, instead of coming along beside it.
                        let course: Vec<Vec3> = line.iter().enumerate().map(|(k, &p)| if k == 0 { start.pos.normalize() } else { to_course(p) }).collect();
                        let axis = |way: &[Reach]| -> Vec<Vec3> { way.iter().flat_map(|r| r.stations.map(|s| s.pos)).collect() };
                        let others: Vec<Vec<Vec3>> = laid.iter().map(|way| axis(way)).collect();
                        let side_of = |p: Vec3| {
                            let p = Spot::new([p.x, p.y, p.z].map(f64::from), Vec3::ZERO);
                            laid[j].iter().map(|r| r.closest(&p)).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(1.0, |c| c.1)
                        };
                        // The way that is clear of all other rivers & turns least, among places to leave its line & to meet the other one
                        let ends = laid[j].iter().filter(|r| r.stations[0].inland > 0.0).count() as f32;
                        let place = t * ends;
                        let mut best: Option<(f32, usize, Joining, Station)> = None;
                        for from in (0..steps - 1).rev().step_by((steps / 12).max(1)) {
                            let side = side_of(course[from]);
                            let heading = (course[from.max(1)] - course[from.max(1) - 1]).normalize();
                            let before: usize = others.iter().map(|o| cuts(&course[..=from], o)).sum();
                            for shift in -6..=6 {
                                let place = place + 0.25 * shift as f32;
                                if !(0.1..ends - 0.1).contains(&place) {
                                    continue;
                                }
                                let (at, along) = laid[j][place as usize].crossing_from(place.fract(), side);
                                let last = Joining::new(course[from], heading, at.pos, along, side);
                                let (far, straight) = ((at.pos - course[from]).length(), (course[from] - at.pos).normalize());
                                let calm = 1.2 * calm_rad(at.flow, start.flow);
                                let bent = 2.0 * (1.0 - Joining::upstream(at.pos, along, side).dot(straight)) + (1.0 + heading.dot(straight));
                                // Its bends & those of the others need room.
                                let beside = course[..=from].iter().copied().chain((0..6).map(|k| last.at(k as f32 / 8.0))).skip(1)
                                    .filter(|&p| others.iter().any(|o| o.iter().any(|&q| (p - q).length() < 0.4 * calm))).count();
                                let cost = 20.0 * (before + others.iter().map(|o| last.crosses(o)).sum::<usize>()) as f32
                                    + bent + 3.0 * (calm.max(0.10 * cell_rad) / far.max(1e-9) - 1.0).max(0.0) + beside as f32
                                    + 0.1 * (shift as f32).abs() + 0.6 * far / cell_rad;
                                if best.as_ref().is_none_or(|b| cost < b.0) {
                                    best = Some((cost, from, last, at));
                                }
                            }
                        }
                        let (_, from, last, at) = best.unwrap_or_else(|| {
                            let (at, along) = laid[j][0].crossing(0.5);
                            let side = side_of(course[0]);
                            (0.0, 0, Joining::new(course[0], (course[1] - course[0]).normalize(), at.pos, along, side), at)
                        });
                        calm = calm_rad(at.flow, start.flow).min(0.5 * len);
                        for k in from + 1..=steps {
                            line[k] = to_map(last.at((k - from) as f32 / (steps - from) as f32));
                        }
                        at
                    });
                    let end_bed_m = trunk.map_or(1.0, |t| t.bed_m).min(start.bed_m);
                    let half_bed_m = if trunk.is_some() { 0.5 * (start.bed_m + end_bed_m) } else { halfway[i].clamp(end_bed_m, start.bed_m) };
                    let mut ground_m = vec![0.0; line.len()];
                    coast.grounds(mesh, &line, &mut vec![i; line.len()], &mut ground_m);
                    let mut stations: Vec<Station> = Vec::with_capacity(steps + 1);
                    for (j, &at) in line.iter().enumerate() {
                        let t = j as f32 / steps as f32;
                        // Water adds up at each confluence, and along the way from the brooks of the cell.
                        let joined = |f: &[f32]| ways.iter().enumerate().filter(|(_, w)| w.joins.is_some_and(|(to, at)| to == k && at <= t)).map(|(m, _)| brought(&ways, m, f)).sum::<f32>();
                        let mine = (k == 0) as u8 as f32;
                        let flow = (start.flow * start.flow + mine * spring * gathered(t) + joined(&perennial)).max(0.0).sqrt();
                        let pos = if j == 0 { start.pos.normalize() } else if let (true, Some(trunk)) = (j == steps, trunk) { trunk.pos } else { to_course(at) };
                        let phase = stations.last().map_or(start.phase, |a| a.phase - turns((pos - a.pos).length(), (0.5 * (a.flow + flow)).max(0.0015)));
                        let left = (1.0 - t) * len / (ESTUARY * cell_rad.max(BROAD_RAD)).min(0.6 * cell_rad);
                        // Tides slow it down: it wanders less & less, and its water mixes with that of the sea.
                        let tidal = if trunk.is_some() { 0.0 } else { smoothstep(tidal_rad(start.flow, cell_rad), 0.0, (1.0 - t) * len) };
                        let bed_m = if t < 0.5 { lerp(start.bed_m, half_bed_m, 2.0 * t) } else { lerp(half_bed_m, end_bed_m, 2.0 * t - 1.0) };
                        // Tributaries that come through lower ground bring it down to their own level.
                        let met = ways.iter().filter(|w| w.joins.is_some_and(|(to, at)| to == k && at <= t + 1.0 / count as f32));
                        let bed_m = met.filter_map(|w| w.from).map(|d| outlet_m[d]).fold(bed_m, f32::min);
                        // It comes down with the ground: lowlands would see it pass on a dyke.
                        let bed_m = stations.last().map_or(bed_m, |above| {
                            bed_m.min(ground_m[j].max(1.0)).min(above.bed_m).max(end_bed_m)
                        });
                        stations.push(Station {
                            pos,
                            size: (start.size * start.size + mine * own * t + joined(&discharge)).sqrt(),
                            flow,
                            phase,
                            bed_m,
                            loose: if calm > 0.0 { ((1.0 - t) * len / calm).min(1.0) } else { 1.0 },
                            glacial: lerp(start.glacial, traces.glacial[i], t),
                            plain: lerp(start.plain, plain[i], t),
                            sinuous: lerp(start.sinuous, sinuous[i], t) * (1.0 - 0.8 * tidal),
                            salt: 0.5 * tidal,
                            braided: start.braided * (1.0 - t),
                            flare: if trunk.is_some() { 0.0 } else { wide * (1.0 - left).max(0.0) },
                            wet: lerp(start.wet, wet[way.from.unwrap_or(i)].max(mine * wet[i]), t),
                            ..start
                        });
                    }
                    let mut reaches: Vec<Reach> = (0..count).map(|k| Reach::along(&stations[k * PIECES..=(k + 1) * PIECES])).collect();
                    if trunk.is_none() {
                        // The current goes on a little way into the sea, where it makes no land.
                        let last = Station { inland: 0.0, ..stations[steps] };
                        reaches.push(Reach::plume(last, to_course(way.beyond), cell_rad));
                    }
                    laid.push(reaches);
                }
                (i, Arc::new(laid))
            })
            .collect();

        crate::stop::check();
        // Deltas: large rivers laden with sediment push that shore outwards, the largest first.
        let mut mouths: HashMap<usize, Vec<(Vec3, usize)>> = HashMap::new();
        let found: Vec<(usize, Vec3, usize)> = ends.par_iter().flat_map_iter(|(i, laid)| {
            let last = laid.iter().filter_map(|way: &Vec<Reach>| way.last()).filter(|r| r.stations[0].inland == 0.0 && r.bounds.size > SIZE_STREAM);
            last.map(|r| { let at = to_map(r.stations[0].pos); (mesh.nearest_cell_from(at, *i), at, *i) })
        }).collect();
        found.into_iter().for_each(|(cell, at, i)| mouths.entry(cell).or_default().push((at, i)));
        let mut deltas: Vec<Delta> = Vec::new();
        let mut delta_of: Vec<Vec<u32>> = (0..n).into_par_iter().map(|_| Vec::new()).collect();
        let mut ends_in_delta = vec![false; n];
        let mut largest: Vec<usize> = (0..ends.len()).collect();
        largest.sort_by(|&a, &b| discharge[ends[b].0].total_cmp(&discharge[ends[a].0]).then(a.cmp(&b)));
        // How far deltas matter to each other
        let nearby = |i: usize| near_cells(mesh, i, (2.0 * unit / cell_rad).round() as usize);
        // `built` are the deltas already there around.
        let build = |(i, laid): &(usize, Arc<Vec<Vec<Reach>>>), built: &[&Delta]| -> Option<Arc<Mouth>> {
            let i = *i;
            let size = discharge[i].sqrt();
            let laden = size > SIZE_DELTA && perennial[i].sqrt() > 0.5 * SIZE_DELTA && traces.glacial[i] <= 0.3 && h[i] <= 500.0
                && hash01(i as u32 ^ 0x0DE17A) < DELTA_SHARE + smoothstep(0.03, 0.05, size);
            let mut stem = laid.first().filter(|s| laden && s.len() > 1 && s[s.len() - 1].stations[0].inland == 0.0)?.clone();
            let grown = smoothstep(SIZE_DELTA, 0.055, size);
            let (mouth, sea) = (stem[stem.len() - 1].stations[0], stem.len() - 1);
            // Its arms part from the river itself.
            let head = lerp(DELTA_HEAD.0, DELTA_HEAD.1, grown) * unit;
            // Across fine cells, the river that they part from comes from further up.
            let mut upper: Vec<Reach> = Vec::new();
            let mut below = i;
            while unit > cell_rad && upper.len() < 6 && (stem[0].stations[0].pos - mouth.pos).length().max(upper.last().map_or(0.0, |r| (r.stations[0].pos - mouth.pos).length())) <= head {
                let Some(&c) = inflow_of(below).first() else { break };
                let Some(&main) = inflow_of(c).first() else { break };
                upper.push(Reach::curve(entry(main, c), node[c], entry(c, below)));
                below = c;
            }
            let (fork, _) = stem[..sea].iter().rev().chain(&upper).flat_map(|r| [0.75, 0.5, 0.25, 0.0].map(|t| r.crossing(t)))
                .find(|(s, _)| (s.pos - mouth.pos).length() > head)
                .unwrap_or_else(|| upper.last().unwrap_or(&stem[0]).crossing(0.0));
            let shore = Shore::as_wide(&coast, mesh, i, unit);
            let others: Vec<Vec3> = nearby(i).iter().filter_map(|c| mouths.get(c)).flatten().filter(|m| m.1 != i || (m.0 - to_map(mouth.pos)).length() > 1e-6).map(|m| m.0).collect();
            let advance = lerp(DELTA_ADVANCE.0, DELTA_ADVANCE.1, grown);
            let arms = 2 + (2.6 * grown + hash01(i as u32 ^ 0xA7)) as usize;
            let far = (fork.pos - mouth.pos).length() > 0.05 * unit;
            let delta = far.then(|| Delta::build(&shore, to_map(fork.pos), to_map(mouth.pos), advance, arms, &others, built)).flatten()?;
            // Its arms end where the land does, as the maps draw it.
            let tip = |angle: f32| {
                let (from, to) = delta.edges(angle);
                let land = |r: f32| {
                    let p = delta.at(r, angle);
                    let ground = coast.ground_m(mesh, p, i);
                    let built = delta.cover(p, |p| ragged_edge(&coast.meander, p, unit, COURSE_NYQUIST)).0;
                    ground + (3.0 - ground).max(0.0) * built > 0.0
                };
                (0..=60).map(|k| lerp(1.1 * to, from, k as f32 / 60.0)).find(|&r| land(r)).unwrap_or(to)
            };
            for r in &mut stem[..sea] {
                r.stations.iter_mut().for_each(|s| { s.flare *= 0.25; s.salt = 0.0; });
            }
            let from = Station { flare: 0.25 * mouth.flare, salt: 0.0, ..mouth };
            // In several pieces where cells are so fine that one would span two of them
            let to = to_course(delta.at(tip(0.0), 0.0));
            let pieces = if unit > cell_rad { 3 } else { 1 };
            stem.pop();
            for k in 1..=pieces {
                let from = if k == 1 { from } else { stem[stem.len() - 1].stations[PIECES] };
                stem.push(Reach::straight(from, (from.pos + (to - from.pos) * (1.0 / (pieces + 1 - k) as f32)).normalize()));
            }
            // Its water now meets the sea in front of the land it has built.
            let out_at_sea = |last: Station, angle: f32| Reach::plume(last, to_course(delta.at(tip(angle) + PLUME.1 * unit, angle)), unit);
            let end = stem.len() - 1;
            stem[end].mix_with_the_sea();
            let last = stem[end].stations[PIECES];
            stem.push(out_at_sea(last, 0.0));
            // More points of an arm are looked at across fine cells: some fall on the very line of the former shore.
            let slack = if unit > cell_rad { 0.045 } else { 0.0 };
            let dry = |p: Vec3| delta.holds(p, slack) || !shore.is_sea(p);
            let share = 0.30 / delta.arms.len().max(2) as f32;
            let mut arms: Vec<Reach> = Vec::new();
            let mut branch = |from: Station, a: Vec3, via: Vec3, angle: f32, share: f32| {
                let end = delta.at(tip(angle), angle);
                // In more pieces across fine cells, as above
                let half = if unit > cell_rad { 4 } else { 1 } * PIECES;
                let line: Vec<Vec3> = (0..=2 * half).map(|k| bend_at(a, via, end, k as f32 / (2 * half) as f32).normalize()).collect();
                // An arm that would cross a bay on its way never formed.
                let limit = 0.94 * delta.edges(angle).1;
                if !line.iter().filter(|p| (**p - delta.apex).length() < limit).all(|&p| dry(p)) {
                    return None;
                }
                let first = Station { size: size * share.sqrt(), flow: mouth.flow * share.sqrt(), inland: 0.0, glacial: 0.0, plain: 0.0, braided: 0.0, sinuous: 0.5, flare: 0.0, ..from };
                let mut stations = vec![first];
                // It parts at the level of the river, or it would dig a hole there, and is down to the sea halfway.
                let low_m = from.bed_m.min(1.0);
                for (k, p) in (1..).zip(&line[1..]) {
                    let a = stations[stations.len() - 1];
                    let pos = to_course(*p);
                    stations.push(Station { pos, phase: a.phase - turns((pos - a.pos).length(), a.flow.max(0.0015)), bed_m: (lerp(from.bed_m, low_m, (k as f32 / half as f32).min(1.0)) - 0.03 * (k * PIECES) as f32 / half as f32).max(0.5), ..a });
                }
                let mut arm: Vec<Reach> = (0..2 * half / PIECES).map(|k| Reach::along(&stations[k * PIECES..=(k + 1) * PIECES])).collect();
                let last = arm.len() - 1;
                arm[last].mix_with_the_sea();
                let beyond = out_at_sea(arm[last].stations[PIECES], angle);
                arms.extend(arm);
                arms.push(beyond);
                Some((stations[half], line[half]))
            };
            for &angle in delta.arms.iter().filter(|a| **a != 0.0) {
                let r = tip(angle);
                let Some((half, at)) = branch(fork, delta.apex, delta.at(0.45 * r, 0.35 * angle), angle, share) else { continue };
                // The arms of the largest rivers part again.
                let turn = angle + angle.signum() * 0.24;
                let (old, new) = delta.edges(turn);
                if size > 0.032 && new - old > 0.2 * advance * unit {
                    branch(half, at, delta.at(0.78 * tip(turn), lerp(angle, turn, 0.55)), turn, 0.5 * share);
                }
            }
            let mut under: Vec<usize> = Vec::new();
            if unit > cell_rad {
                // Every cell it reaches
                let far = 1.25 * (0..=16).map(|k| delta.edges(-1.2 + 0.15 * k as f32).1).fold(0.0, f32::max) + 0.6 * cell_rad;
                let first = mesh.nearest_cell_from(delta.apex, i);
                under = near_cells(mesh, first, (1.2 * far / cell_rad) as usize + 1);
                under.retain(|&c| (mesh.positions[c] - delta.apex).length() < far);
            }
            let edges = (0..=16).map(|k| -1.2 + 0.15 * k as f32).flat_map(|a| { let r = delta.edges(a).1; [delta.at(r, a), delta.at(0.5 * r, a)] });
            let cells = edges.chain([delta.apex]).map(|p| mesh.nearest_cell_from(p, i)).chain(under).collect();
            Some(Arc::new((delta, stem, arms, cells)))
        };
        // Nearly all are alone: they are first built as if all of them were, at once, and those that are not once again.
        let former_mouth = |i: usize| former_end(i, delta_rings).map(|(past, k)| &past.mouths[k]);
        let alone: Vec<Option<Arc<Mouth>>> = ends.par_iter().map(|end| if let Some(known) = former_mouth(end.0) { known.1.clone() } else { build(end, &[]) }).collect();
        let mut made: Vec<(Vec<usize>, Option<Arc<Mouth>>)> = vec![Default::default(); ends.len()];
        // Cell of the river of each delta, and whether the former network had the same
        let mut owners: Vec<(usize, bool)> = Vec::new();
        for &k in &largest {
            let i = ends[k].0;
            let known = former_mouth(i);
            let mut kept = known.is_some();
            let (mut beside, mut mouth) = (Vec::new(), alone[k].clone());
            // A neighbor only ever leaves less room.
            if mouth.is_some() || known.is_some_and(|k| !k.0.is_empty()) {
                let mut around: Vec<u32> = nearby(i).iter().flat_map(|&c| delta_of[c].iter().copied()).collect();
                around.sort_unstable();
                around.dedup();
                beside = around.iter().map(|&k| owners[k as usize].0).collect();
                kept = known.is_some_and(|k| k.0 == beside) && around.iter().all(|&k| owners[k as usize].1);
                if !kept && !(around.is_empty() && known.is_none()) {
                    mouth = build(&ends[k], &around.iter().map(|&k| &deltas[k as usize]).collect::<Vec<_>>());
                }
            }
            made[k] = (beside, mouth.clone());
            if let Some((delta, _, _, cells)) = mouth.as_deref() {
                ends_in_delta[i] = true;
                for &cell in cells {
                    if !delta_of[cell].contains(&(deltas.len() as u32)) {
                        delta_of[cell].push(deltas.len() as u32);
                    }
                }
                deltas.push(delta.clone());
                owners.push((i, kept));
            }
        }
        let last_courses = ends.par_iter().zip(&made).filter_map(|((i, laid), made)| {
            let inland = made.1.as_deref().map_or(laid.first(), |m| Some(&m.1))?.iter().filter(|r| r.stations[0].inland > 0.0);
            Some((*i as u32, inland.enumerate().flat_map(|(k, r)| &r.stations[(k > 0) as usize..]).map(|s| s.pos).collect()))
        }).collect();
        // Reaches that end rivers, each with the cell it lies in.
        let mut placed: Vec<(usize, &Reach)> = largest.par_iter().flat_map_iter(|&k| {
            let ((i, laid), mouth) = (&ends[k], made[k].1.as_deref());
            let ways = laid.iter().enumerate().map(move |(j, way)| mouth.filter(|_| j == 0).map_or(way, |m| &m.1));
            let reaches = mouth.into_iter().flat_map(|m| &m.2).chain(ways.flatten());
            reaches.map(|r| (mesh.nearest_cell_from(r.bounds.mid.normalize(), *i), r))
        }).collect();
        placed.sort_by_key(|p| p.0);
        // Rivers of each cell, on all threads. First what goes through it: where its river leaves it, the cells whose rivers
        // flow into it, and the reach of the largest one.
        let through = |i: usize| -> Option<(Station, Vec<usize>, Option<Reach>)> {
            let r = drainage.receiver[i] as usize;
            let size = discharge[i].sqrt();
            if ends_here(i) || h[i] <= 0.0 || r == i || size <= SIZE_DRY {
                return None;
            }
            let to_sea = h[r] <= 0.0;
            let (end_glacial, end_plain) = blend(i, r);
            let (end_sinuous, end_braided) = shape(i, r);
            let end = Station {
                pos: middle(i, r),
                size,
                bed_m: if to_sea { -FJORD_SILL_M } else { outlet_m[i] },
                inland: if to_sea { 0.0 } else { 1.0 },
                glacial: end_glacial,
                plain: end_plain,
                order: order_of(i),
                phase: phase_between(i, r),
                sinuous: end_sinuous,
                braided: end_braided,
                flare: 0.0,
                wet: wet[i], flow: perennial[i].sqrt(), pool: 0.0, salt: 0.0, loose: 1.0, lift_m: 0.0,
            };
            let inflow = inflow_of(i);
            let stem = inflow.first().map(|&main| Reach::curve(entry(main, i), node[i], end).through(halfway[i]));
            Some((end, inflow, stem))
        };
        // Then all of them: `river` is what `through` gives, whose reach has come down to the ground. Those that must still do
        // are `loose`.
        let lay = |i: usize, river: Option<(Station, Vec<usize>, Option<Reach>)>, reaches: &mut Vec<Reach>, loose: &mut Vec<(usize, usize)>, pools: &mut usize| {
            if ends_here(i) {
                return;
            }
            if h[i] <= 0.0 {
                // Only fjords go on here: other rivers have met the shore.
                for &d in donors[i].iter().filter(|&&d| sea_reach[d as usize] > 0) {
                    let d = d as usize;
                    let start = middle(d, i);
                    let (glacial, plain, order) = traits(d);
                    let (sinuous, braided) = shape(d, i);
                    let end = Station {
                        pos: node[i],
                        size: discharge[d].sqrt(),
                        // The sea floor is not the river's to dig.
                        bed_m: -5.0,
                        inland: 0.0,
                        glacial,
                        plain,
                        order,
                        phase: phase[i],
                        sinuous,
                        braided,
                        flare: 0.0,
                        wet: wet[d], flow: perennial[d].sqrt(), pool: 0.0, salt: 0.0, loose: 1.0, lift_m: 0.0,
                    };
                    let first = Station { pos: start, bed_m: -FJORD_SILL_M, phase: phase_between(d, i), ..end };
                    reaches.push(Reach::curve(first, (start + node[i]) * 0.5, end));
                }
                return;
            }
            let r = drainage.receiver[i] as usize;
            let size = discharge[i].sqrt();
            let Some((end, inflow, stem)) = river else {
                // Rivers end in the lake of a closed basin, or in one that evaporates their water.
                for &d in &donors[i] {
                    let d = d as usize;
                    let start = middle(d, i);
                    let (glacial, plain, order) = traits(d);
                    let (sinuous, braided) = shape(d, i);
                    let end = Station {
                        pos: node[i],
                        size: discharge[d].sqrt(),
                        bed_m: halfway[i],
                        inland: 1.0,
                        glacial,
                        plain,
                        order,
                        phase: phase[i],
                        sinuous,
                        braided,
                        flare: 0.0,
                        wet: wet[d], flow: perennial[d].sqrt(), pool: 0.0, salt: 0.0, loose: 1.0, lift_m: 0.0,
                    };
                    let first = Station { pos: start, bed_m: outlet_m[d], phase: phase_between(d, i), ..end };
                    reaches.push(Reach::curve(first, (start + node[i]) * 0.5, end));
                }
                return;
            };
            let to_sea = h[r] <= 0.0;
            if donors[i].is_empty() {
                let source = source(i);
                reaches.push(Reach::curve(source, (source.pos + end.pos) * 0.5, end));
            }
            // The largest river goes through; the others flow into it one after the other.
            let (Some((&main, others)), Some(mut stem)) = (inflow.split_first(), stem) else { return };
            // Where rain & snow pile up against mountains, glaciers dug the valleys deeper than their
            // way out & left a moraine across: long narrow lakes, as along the southern Andes.
            let suitable = traces.glacial[i] > 0.25
                && rugged[i] > 0.12
                && h[i] > 120.0
                && !to_sea
                && aridity(i) > 0.75
                && climate.temperature_c[i] > -6.0
                && (0.003..0.035).contains(&size)
                && water.lakes.lake_at(i).is_none()
                && water.lakes.lake_at(r).is_none();
            // As many along a valley, however short its reaches: the shorter, the narrower too.
            let grain = (cell_rad / BROAD_RAD).min(1.0);
            if suitable && hash01(i as u32 ^ 0x1A4E) < POOL_SHARE * grain {
                let wide = lerp(POOL.0, POOL.1, hash01(i as u32 ^ 0x77B1)) * grain.sqrt();
                let level = stem.stations[PIECES - 1].bed_m;
                for (s, shape) in stem.stations.iter_mut().zip(POOL_SHAPE) {
                    s.pool = wide * shape;
                    if shape > 0.0 {
                        s.bed_m = level;
                    }
                }
                *pools += 1;
            }
            // Tributaries of each side meet it one after the other, as they come.
            let turn = |p: Vec3| {
                let (east, north) = node[i].tangent_basis();
                let of = |p: Vec3| (p - node[i]).dot(north).atan2((p - node[i]).dot(east));
                (of(p) - of(stem.stations[0].pos)).rem_euclid(std::f32::consts::TAU)
            };
            let way_out = turn(end.pos);
            let mut joins: Vec<(usize, f32, f32)> = Vec::new();
            // `tangent_basis` turns clockwise, from upstream over the left bank first.
            for side in [1.0f32, -1.0] {
                let from = |d: usize| if side > 0.0 { turn(middle(d, i)) } else { std::f32::consts::TAU - turn(middle(d, i)) };
                let mut comers: Vec<usize> = others.iter().copied().filter(|&d| (turn(middle(d, i)) < way_out) == (side > 0.0)).collect();
                comers.sort_by(|&a, &b| from(a).total_cmp(&from(b)));
                let ways: Vec<(Vec3, Vec3)> = comers.iter().map(|&d| (middle(d, i).normalize(), (node[i] - node[d]).normalize())).collect();
                let places = confluences(&stem, side, &ways, sea_reach[i] > 0, cell_rad);
                joins.extend(comers.into_iter().zip(places).map(|(d, t)| (d, side, t)));
            }
            // A tributary that comes through lower ground brings the river down to its own level.
            if !still(i) {
                for &(d, _, t) in &joins {
                    stem.stations[(t * PIECES as f32) as usize..].iter_mut().for_each(|s| s.bed_m = s.bed_m.min(outlet_m[d]));
                }
            }
            // Water adds up at each confluence, and along the way from the brooks of the cell.
            let own = discharge[i] - inflow.iter().map(|&d| discharge[d]).sum::<f32>();
            let spring = perennial[i] - inflow.iter().map(|&d| perennial[d]).sum::<f32>();
            for (k, s) in stem.stations.iter_mut().enumerate() {
                let t = k as f32 / PIECES as f32;
                let joined = joins.iter().filter(|j| j.2 <= t);
                s.flow = (perennial[main] + spring * gathered(t) + joined.map(|j| perennial[j.0]).sum::<f32>()).max(0.0).sqrt();
            }
            if own >= 0.0 {
                for (k, s) in stem.stations.iter_mut().enumerate() {
                    let t = k as f32 / PIECES as f32;
                    let joined = joins.iter().filter(|j| j.2 <= t);
                    s.size = (discharge[main] + own * t + joined.map(|j| discharge[j.0]).sum::<f32>()).sqrt();
                }
                stem.stations[PIECES].size = size;
            }
            for &(d, side, t) in &joins {
                let start = entry(d, i);
                let start = Station { pos: start.pos.normalize(), ..start };
                let (at, along) = stem.crossing_from(t, side);
                let way = Joining::new(start.pos, (node[i] - node[d]).normalize(), at.pos, along, side);
                let len = way.length().max(1e-9);
                let calm = (calm_rad(perennial[i].sqrt(), start.flow) / len).clamp(0.02, 0.40);
                let end_bed_m = at.bed_m.min(start.bed_m);
                let mut stations = [start; PIECES + 1];
                for k in 1..=PIECES {
                    let t = if k == PIECES { 1.0 } else { (1.0 - calm) * k as f32 / (PIECES - 1) as f32 };
                    let (above, pos) = (stations[k - 1].pos, if k == PIECES { at.pos } else { way.at(t) });
                    stations[k] = Station {
                        pos,
                        bed_m: lerp(start.bed_m, end_bed_m, t),
                        glacial: lerp(start.glacial, at.glacial, t),
                        phase: stations[k - 1].phase - turns((pos - above).length(), start.flow.max(0.0015)),
                        loose: if k == PIECES { 0.0 } else { 1.0 },
                        ..start
                    };
                }
                let reach = Reach::along(&stations);
                if !still(i) {
                    loose.push((reaches.len(), i));
                }
                reaches.push(reach);
            }
            reaches.push(stem);
        };
        // How many `lay` gives follows from the rivers that come in: all go straight to their place, on all threads, since
        // those of the finest mesh take 3 GB.
        let own: Vec<u8> = (0..n).into_par_iter().map(|i| {
            if ends_here(i) {
                0
            } else if h[i] <= 0.0 {
                donors[i].iter().filter(|&&d| sea_reach[d as usize] > 0).count() as u8
            } else if drainage.receiver[i] as usize == i || discharge[i].sqrt() <= SIZE_DRY {
                donors[i].len() as u8
            } else {
                donors[i].len().max(1) as u8
            }
        }).collect();
        let mut offsets = Vec::with_capacity(n + 1);
        offsets.push(0u32);
        let mut sent = placed.iter().peekable();
        for (i, &own) in own.iter().enumerate() {
            let sent = std::iter::from_fn(|| sent.next_if(|p| p.0 == i)).count();
            offsets.push(offsets[i] + u32::from(own) + sent as u32);
        }
        let count = offsets[n] as usize;
        let (mut reaches, mut bounds, mut lines) = (Vec::with_capacity(count), Vec::with_capacity(count), Vec::with_capacity(count));
        const RUN: usize = 32 * BLOCK;
        let mut rooms = Vec::with_capacity(n.div_ceil(RUN));
        let mut left = (&mut reaches.spare_capacity_mut()[..count], &mut bounds.spare_capacity_mut()[..count], &mut lines.spare_capacity_mut()[..count]);
        for cells in (0..n).step_by(RUN).map(|first| first..n.min(first + RUN)) {
            let size = (offsets[cells.end] - offsets[cells.start]) as usize;
            let (a, b, c) = (left.0.split_at_mut(size), left.1.split_at_mut(size), left.2.split_at_mut(size));
            left = (a.1, b.1, c.1);
            rooms.push((cells, a.0, b.0, c.0));
        }
        // Large buffers are given back to the system at once, and cost more to ask for again than to fill.
        let pools = rooms.into_par_iter().map_init(|| (Vec::new(), Vec::new()), |(laid, rivers): &mut (Vec<Reach>, Vec<_>), (run, reaches, bounds, lines)| {
            let (mut pools, mut at) = (0, 0);
            let mut placed = placed[placed.partition_point(|p| p.0 < run.start)..].iter().peekable();
            for block in run.clone().step_by(BLOCK) {
                let cells = block..run.end.min(block + BLOCK);
                rivers.extend(cells.clone().map(|i| if same(i, LAY_RINGS).is_some() { None } else { through(i) }));
                let mut stems: Vec<(&mut Reach, usize)> = cells.clone().zip(rivers.iter_mut()).filter(|(i, _)| !still(*i))
                    .filter_map(|(i, river)| Some((river.as_mut()?.2.as_mut()?, i))).collect();
                let ground_m = drawn_m(&stems.iter().flat_map(|(stem, i)| stem.above_its_end(*i)).collect::<Vec<_>>());
                stems.iter_mut().zip(ground_m.chunks(PIECES - 1)).for_each(|((stem, _), m)| stem.settle(m));
                let mut loose = Vec::new();
                for (i, river) in cells.zip(rivers.drain(..)) {
                    let first = laid.len();
                    match same(i, LAY_RINGS) {
                        Some((rivers, _)) => {
                            laid.extend_from_slice(rivers.own(i));
                            pools += laid[first..].iter().any(|r| r.stations.iter().any(|s| s.pool > 0.0)) as usize;
                        }
                        None => lay(i, river, laid, &mut loose, &mut pools),
                    }
                    assert_eq!(laid.len() - first, usize::from(own[i]), "reaches of cell {i}");
                    while let Some(&(_, reach)) = placed.next_if(|p| p.0 == i) {
                        laid.push(reach.clone());
                    }
                }
                let ground_m = drawn_m(&loose.iter().flat_map(|&(at, i)| laid[at].above_its_end(i)).collect::<Vec<_>>());
                loose.iter().zip(ground_m.chunks(PIECES - 1)).for_each(|(&(at, _), m)| laid[at].settle(m));
                for mut reach in laid.drain(..) {
                    if !coast.hand.is_empty() {
                        reach.stations.iter_mut().filter(|s| coast.hand.nears(s.pos.normalize())).for_each(|s| s.lift_m = coast.touch(to_map(s.pos)).lift_m);
                    }
                    bounds[at] = MaybeUninit::new(reach.bounds);
                    lines[at] = MaybeUninit::new(Segments::new(&reach.stations.map(|s| s.pos), 1e-20));
                    reaches[at] = MaybeUninit::new(reach);
                    at += 1;
                }
            }
            assert_eq!(at, reaches.len());
            pools
        }).sum();
        // SAFETY: each run of cells has filled the whole of its room.
        unsafe {
            reaches.set_len(count);
            bounds.set_len(count);
            lines.set_len(count);
        }
        let (far_offsets, far) = if fine_orders(cell_rad) > 0.0 { main_rivers(mesh, &offsets, &bounds) } else { (Vec::new(), Vec::new()) };
        let workings = Workings { ground_of, river_of, ground, ends, mouths: made };
        let rivers = Self {
            receiver: drainage.receiver.par_iter().copied().collect(),
            discharge,
            strahler,
            basin,
            plain,
            fjord: sea_reach.par_iter().map(|&k| k > 0).collect(),
            pools,
            deltas,
            delta_of,
            ends_in_delta,
            last_courses,
            coast,
            offsets,
            own,
            bounds,
            lines,
            reaches,
            far_offsets,
            far,
            wetness: (0..n).into_par_iter().map(|i| wetness(local[i], yields[i])).collect(),
            landlocked: (0..n)
                .into_par_iter()
                .map(|i| (h[i] > 0.0 && mesh.neighbors_of(i).iter().all(|&nb| h[nb as usize] > 0.0)) as u8 as f32)
                .collect(),
            cell_rad,
            radius_m,
            local,
            yields,
            soaked,
            thawed: climate.temperature_c.par_iter().map(|&t| smoothstep(-9.0, -4.0, t)).collect(),
            plains: (0..n)
                .into_par_iter()
                .map(|i| {
                    let drops = mesh.neighbors_of(i).iter().map(|&nb| (h[nb as usize].max(0.0) - h[i].max(0.0)).abs());
                    (1.0 - smoothstep(0.04, 0.25, rugged[i])) * (1.0 - smoothstep(200.0, 450.0, drops.fold(0.0, f32::max)))
                })
                .collect(),
            perennial,
            ground_m: h.par_iter().copied().collect(),
            rugged: rugged.par_iter().copied().collect(),
            trees: Trees(zeros(n)),
        };
        // Hundreds of MB to give back: what follows need not wait for that.
        rayon::spawn(move || drop((node, donors, outlet_m, halfway, phase, sinuous, braided, humid, wet)));
        (rivers, workings)
    }


    /// True on the last land cell of a river that ends in a delta.
    pub fn has_delta(&self, cell: usize) -> bool {
        self.ends_in_delta[cell]
    }

    /// Reaches of the rivers of a cell, without those that only cross it on their way to the sea.
    fn own(&self, cell: usize) -> &[Reach] {
        let first = self.offsets[cell] as usize;
        &self.reaches[first..first + self.own[cell] as usize]
    }

    /// Points of the main river of a land cell, from upstream to downstream.
    pub fn course(&self, cell: usize) -> Vec<Vec3> {
        if let Some(course) = self.last_courses.get(&(cell as u32)) {
            return course.clone();
        }
        let inland = self.own(cell).iter().filter(|r| r.stations[0].inland > 0.0);
        let main = inland.max_by(|a, b| a.stations[0].size.total_cmp(&b.stations[0].size));
        main.map_or(Vec::new(), |r| r.stations.iter().map(|s| s.pos).collect())
    }

    /// Brooks of a land cell, grown on first use.
    #[cfg(feature = "kernel")]
    #[inline]
    fn tree(&self, _mesh: &SphereMesh, cell: usize) -> &Tree {
        static NONE: Tree = Tree::none();
        match self.trees.0[cell].get() {
            Some(tree) => tree,
            None => {
                world_core::missing(1 << 63 | cell as u64);
                &NONE
            }
        }
    }

    /// Memory that a copy takes, or a little more.
    pub fn bytes(&self) -> usize {
        const REACH: usize = size_of::<Reach>() + size_of::<Bounds>() + size_of::<Segments<8>>();
        (64 << 20) + self.reaches.len() * REACH + self.receiver.len() * 200
    }
    /// Bytes of its three largest arrays, which hold no pointers, and how to copy the rest once they are elsewhere, at
    /// the addresses given: on the card. Such a copy must neither be read nor dropped here.
    pub fn apart(&self) -> ([&[u8]; 3], impl FnOnce([u64; 3]) -> Self + '_) {
        const fn plain<T: Copy>() -> usize {
            size_of::<T>()
        }
        const { assert!(size_of::<Reach>() == (PIECES + 1) * plain::<Station>() + plain::<Bounds>()) };
        const { assert!(size_of::<Segments<8>>() == 8 * (3 * plain::<f64>() + 4 * plain::<f32>() + plain::<Vec3>())) };
        fn bytes<T>(v: &[T]) -> &[u8] {
            // SAFETY: numbers without padding, as checked above.
            unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
        }
        fn there<T>(at: u64, v: &[T]) -> Vec<T> {
            // SAFETY: never read nor dropped here.
            unsafe { Vec::from_raw_parts(at as *mut T, v.len(), v.len()) }
        }
        ([bytes(&self.reaches), bytes(&self.bounds), bytes(&self.lines)], move |at| {
            // SAFETY: never dropped: what it shares with `self` is only cloned.
            let mut rest = std::mem::ManuallyDrop::new(unsafe { std::ptr::read(self) });
            // SAFETY: the former arrays still belong to `self`.
            unsafe {
                std::ptr::write(&mut rest.reaches, Vec::new());
                std::ptr::write(&mut rest.bounds, Vec::new());
                std::ptr::write(&mut rest.lines, Vec::new());
            }
            let mut copy = Self::clone(&rest);
            copy.reaches = there(at[0], &self.reaches);
            copy.bounds = there(at[1], &self.bounds);
            copy.lines = there(at[2], &self.lines);
            copy
        })
    }
    /// Slots of the trees of some cells, already grown.
    pub fn slots(&self, cells: &[usize]) -> Slots {
        Slots(cells.iter().map(|&c| self.trees.0[c].clone()).collect())
    }
    /// Bytes of a slot without any tree.
    pub fn empty_slot(&self) -> Vec<u8> {
        let slot = std::mem::ManuallyDrop::new(OnceLock::<Box<Tree>>::new());
        let mut out = vec![0u8; std::mem::size_of_val(&slot)];
        // SAFETY: plain copy of bytes, whose uninitialized ones do not matter.
        unsafe { std::ptr::copy_nonoverlapping(&slot as *const _ as *const u8, out.as_mut_ptr(), out.len()) };
        out
    }
    /// Where the first slot is.
    pub fn first_slot(&self) -> *const u8 {
        self.trees.0.as_ptr() as *const u8
    }
    pub fn grow_tree(&self, mesh: &SphereMesh, cell: usize) {
        self.grown(mesh, cell);
    }
    #[cfg(feature = "kernel")]
    fn grown(&self, _: &SphereMesh, _: usize) {}
    #[cfg(not(feature = "kernel"))]
    fn grown(&self, mesh: &SphereMesh, cell: usize) {
        self.tree(mesh, cell);
    }
    pub fn is_land(&self, cell: usize) -> bool {
        self.ground_m[cell] > 0.0
    }

    #[cfg(not(feature = "kernel"))]
    fn tree(&self, mesh: &SphereMesh, cell: usize) -> &Tree {
        self.trees.0[cell].get_or_init(|| {
            let reaches = |i: usize| {
                let all = &self.reaches[self.offsets[i] as usize..self.offsets[i + 1] as usize];
                all.iter().filter(|r| r.stations[0].inland > 0.0)
            };
            const BANKS: usize = 2 * PIECES;
            let mut banks = Vec::new();
            if self.ground_m[cell] > 0.0 {
                for reach in reaches(cell) {
                    // Brooks join a young river once it can hold them.
                    let first = if reach.stations[0].size == 0.0 { BANKS / 2 } else { 0 };
                    for k in first..=BANKS {
                        // Where the river crosses the axis of its valley, whatever its meanders.
                        reach.banks(k as f32 / BANKS as f32, |bank| banks.push(bank));
                    }
                }
            }
            let around = std::iter::once(cell).chain(mesh.neighbors_of(cell).iter().map(|&nb| nb as usize));
            let barriers = around
                .flat_map(|i| reaches(i).flat_map(|r| r.stations.windows(2).map(|w| (w[0].pos, w[1].pos))))
                .collect();
            let rugged = self.rugged[cell];
            let floor_m = |p: Vec3| {
                if mesh.nearest_cell_from(p, cell) != cell {
                    return None;
                }
                // The ground that the maps draw there: a mean of the cells around would leave brooks high above
                // its hollows, and the country they hold up would end in a cliff where their reach does.
                // No spring lies in the bays that the maps add.
                let ground = self.coast.ground_m(mesh, drawn_at(self.cell_rad, &self.coast.meander, p, BROOK_NYQUIST), cell);
                (ground > 0.0).then_some((ground * (1.0 - 0.28 * rugged) - 3.0).max(1.0))
            };
            let mut tree = Tree::grow(&Soil {
                cell,
                center: mesh.positions[cell],
                cell_rad: self.cell_rad,
                runoff: self.local[cell].max(0.0),
                banks,
                barriers,
                floor_m: &floor_m,
                gorge_m: &|ground| 25.0 + (0.03 + 0.30 * rugged) * ground,
                climb_m: &|below, run, size| below + 1.8 * graded_slope(size.max(SIZE_BROOK.0), rugged) * run * self.radius_m,
                turns: &turns,
                downhill: None,
                reach: valley_reach(self.cell_rad), spacing: spring_spacing(self.cell_rad),
            });
            tree.index_springs(RILL_REACH);
            if !self.coast.hand.is_empty() {
                for p in tree.streams.iter_mut().flat_map(|s| &mut s.points) {
                    p.lift_m = self.coast.touch(drawn_at(self.cell_rad, &self.coast.meander, p.pos, BROOK_NYQUIST)).lift_m;
                }
            }
            Box::new(tree)
        })
    }

    /// Share of the year with water in the brooks of a cell.
    fn wetness(&self, cell: usize) -> f32 {
        self.wetness[cell]
    }

    /// Grows the rills around one spring of a cell. `ground_m` is the altitude of the ground at a
    /// point of the course of rivers (see `drawn_at`), as dug by brooks & larger rivers.
    pub fn grow_rills(&self, mesh: &SphereMesh, cell: usize, spring: usize, ground_m: &dyn Fn(Vec3) -> f32) -> Rills {
        let tree = self.tree(mesh, cell);
        let center = tree.lift(tree.springs[spring]);
        let cell_rad = spring_spacing(self.cell_rad) * self.cell_rad;
        let own = |p: Vec3| {
            (p - center).length() < 1.6 * cell_rad && mesh.nearest_cell_from(p, cell) == cell && tree.owner(p) == Some(spring)
        };
        let (mut banks, mut barriers) = (Vec::new(), Vec::new());
        for stream in tree.around(center) {
            barriers.extend(stream.points.windows(2).map(|w| (w[0].pos, w[1].pos)));
            for k in 0..=16 {
                let (at, downstream) = stream.crossing(k as f32 / 16.0);
                if own(at.pos) {
                    banks.push(Bank { pos: at.pos, downstream, bed_m: at.bed_m, side: 0.0, size: at.size });
                }
            }
        }
        self.for_each_near(mesh, cell, |reach| {
            if reach.stations[0].inland <= 0.0 || !reach.bounds.may_reach(center, 2.0 * cell_rad) {
                return;
            }
            barriers.extend(reach.stations.windows(2).map(|w| (w[0].pos, w[1].pos)));
            for k in 0..=48 {
                reach.banks(k as f32 / 48.0, |bank| {
                    if own(bank.pos) {
                        banks.push(bank);
                    }
                });
            }
        });
        let floor_m = |p: Vec3| {
            if !own(p) {
                return None;
            }
            let ground = ground_m(p);
            (ground > 0.0).then_some((ground - 2.0).max(0.8))
        };
        let grown = Tree::grow(&Soil {
            cell: cell ^ ((spring + 1) << 18),
            center,
            cell_rad,
            runoff: tree.share,
            banks,
            barriers,
            floor_m: &floor_m,
            gorge_m: &|_| 0.0,
            // On hillsides, rills run as steep as the ground.
            climb_m: &|_, _, _| FAR_M,
            turns: &turns,
            downhill: Some(self.radius_m),
            reach: RILL_REACH, spacing: rill_spacing(self.cell_rad),
        });
        Rills { tree: grown, rugged: self.rugged[cell], wet: self.wetness(cell) * self.soaked[cell] }
    }

    /// Springs whose rills may be seen around a point of the map.
    pub fn springs_around(&self, mesh: &SphereMesh, meander: &Noise3D, dir: Vec3, nearest: usize, nyquist: f32, out: &mut Vec<(u32, u16)>) {
        let p = dir + self.bend(meander, dir, None, nyquist);
        self.each_spring(mesh, p, mesh.nearest_cell_from(p, nearest), &mut |cell, spring| out.push((cell, spring)));
    }

    fn each_spring(&self, mesh: &SphereMesh, p: Vec3, center: usize, f: &mut dyn FnMut(u32, u16)) {
        let here = mesh.positions[center];
        for &cell in std::iter::once(&(center as u32)).chain(mesh.neighbors_of(center)) {
            let there = mesh.positions[cell as usize];
            // Distance to the border between both cells.
            let border = ((p - there).length_sq() - (p - here).length_sq()) / (2.0 * (there - here).length()).max(1e-9);
            if self.ground_m[cell as usize] <= 0.0 || (cell as usize != center && border > RILL_REACH) {
                continue;
            }
            self.tree(mesh, cell as usize).springs_near(p, RILL_REACH, |spring| f(cell, spring as u16));
        }
    }

    /// Courses of rills, from upstream to downstream, with their sizes.
    pub fn rill_courses(rills: &Rills) -> Vec<Vec<(Vec3, f32)>> {
        rills.tree.streams.iter().map(|s| s.points.iter().map(|p| (p.pos, p.size)).collect()).collect()
    }

    /// Land cells, every one before the cell it flows into.
    #[cfg(test)]
    fn order_down(&self) -> Vec<usize> {
        let n = self.receiver.len();
        let mut left = vec![0u32; n];
        let flows = |i: usize| self.ground_m[i] > 0.0 && self.receiver[i] as usize != i;
        (0..n).filter(|&i| flows(i)).for_each(|i| left[self.receiver[i] as usize] += 1);
        let mut out: Vec<usize> = (0..n).filter(|&i| self.ground_m[i] > 0.0 && left[i] == 0).collect();
        let mut k = 0;
        while k < out.len() {
            let i = out[k];
            k += 1;
            let r = self.receiver[i] as usize;
            if flows(i) && self.ground_m[r] > 0.0 {
                left[r] -= 1;
                if left[r] == 0 {
                    out.push(r);
                }
            }
        }
        out
    }

    /// True for a cell whose rivers are all dry.
    #[cfg(test)]
    fn traces_nothing(&self, cell: usize) -> bool {
        let own = &self.reaches[self.offsets[cell] as usize..self.offsets[cell + 1] as usize];
        own.iter().all(|r| r.stations.iter().all(|s| s.wet == 0.0 && s.glacial == 0.0))
    }

    /// How flat the country is at a point of the course of rivers, and whether its rivers are free of
    /// ice, in `[0, 1]`.
    pub fn country(&self, mesh: &SphereMesh, p: Vec3, near: usize) -> (f32, f32) {
        self.country_of(&mesh.smooth_weights(p, near))
    }

    #[inline]
    fn country_of(&self, weights: &[(usize, f32); 7]) -> (f32, f32) {
        let (mut plains, mut thawed) = (0.0f32, 0.0f32);
        for &(i, w) in weights {
            plains += w * self.plains[i];
            thawed += w * self.thawed[i];
        }
        // Foothills belong to the plain as soon as half of their surroundings do.
        (smoothstep(0.05, 0.50, plains), thawed)
    }

    /// Number of springs of a cell.
    pub fn spring_count(&self, mesh: &SphereMesh, cell: usize) -> usize {
        self.tree(mesh, cell).springs.len()
    }

    /// Mean flow leaving a cell, in m3/s.
    pub fn discharge_m3s(&self, cell: usize, radius_km: f32) -> f32 {
        flow_m3s(self.perennial[cell], radius_km)
    }

    /// Shift from a point of the map to the one where its rivers are looked up.
    fn bend(&self, meander: &Noise3D, dir: Vec3, exact: Option<[f64; 3]>, nyquist: f32) -> Vec3 {
        bend(self.cell_rad, meander, dir, exact, nyquist)
    }

    /// Where the point `pos` of a course is drawn on the map.
    pub fn drawn_at(&self, meander: &Noise3D, pos: Vec3, nyquist: f32) -> Vec3 {
        drawn_at(self.cell_rad, meander, pos, nyquist)
    }

    /// Courses of the brooks of a cell, from upstream to downstream, with their sizes.
    pub fn brooks(&self, mesh: &SphereMesh, cell: usize) -> Vec<Vec<(Vec3, f32)>> {
        self.tree(mesh, cell).streams.iter().map(|s| s.points.iter().map(|p| (p.pos, p.size)).collect()).collect()
    }

    /// Rivers around `dir`. `nearest` is the mesh cell closest to `dir`, `pixel_rad` the size of
    /// a pixel and `nyquist` the highest noise frequency it can show (0 for the bare course).
    pub fn sample(
        &self,
        mesh: &SphereMesh,
        meander: &Noise3D,
        dir: Vec3,
        nearest: usize,
        pixel_rad: f32,
        nyquist: f32,
    ) -> RiverSample {
        let fine = [f64::from(dir.x), f64::from(dir.y), f64::from(dir.z)];
        self.sample_fine(mesh, meander, dir, fine, nearest, pixel_rad, nyquist, None, self.coast.touch(dir).lift_m)
    }

    /// As `sample`, for `fine`, which is `dir` in double precision, with the rills of `rills`. `lift_m` is the height that
    /// the ground there owes to the brush.
    #[allow(clippy::too_many_arguments)]
    pub fn sample_fine(
        &self,
        mesh: &SphereMesh,
        meander: &Noise3D,
        dir: Vec3,
        fine: [f64; 3],
        nearest: usize,
        pixel_rad: f32,
        nyquist: f32,
        rills: Option<RillSource>,
        lift_m: f32,
    ) -> RiverSample {
        let max_bend = 0.17 * self.cell_rad;
        let valley_cap = (0.28 * self.cell_rad.max(BROAD_RAD)).min(0.45 * self.cell_rad);
        let valley_reach = valley_reach(self.cell_rad);
        // The widest line of the hydrology map is ~6 pixels across.
        let reach_out = valley_cap.max(3.5 * pixel_rad) + max_bend;
        let has_land = |i: usize| self.ground_m[i] > 0.0;
        let brooks = pixel_rad < brook_pixel(self.cell_rad)
            && (has_land(nearest) || mesh.neighbors_of(nearest).iter().any(|&nb| has_land(nb as usize)));
        if !brooks && !self.any_within(mesh, dir, nearest, reach_out, pixel_rad) && !self.near_delta(mesh, nearest) {
            return RiverSample::default();
        }

        let cape = (dir + Vec3::new(6.6, 4.4, 1.2), 5, 6.0 / self.cell_rad, 2.1, 0.55);
        let (shift, capes) = bend_and(self.cell_rad, meander, dir, (pixel_rad < EXACT_PIXEL).then_some(fine), nyquist, cape);
        let spot = Spot::new(fine, shift);
        let p = spot.near;
        let center = mesh.nearest_cell_from(p, nearest);

        let capes = capes.clamp(-1.0, 1.0);
        // Everything known by cell is blended, or the borders of cells would show as straight edges.
        let nearby = mesh.smooth_weights(p, center);
        // In flat country nothing is left of rivers without water: silt & sand fill their valleys.
        let (plains, thawed) = self.country_of(&nearby);
        let blend = |f: &dyn Fn(usize) -> f32| nearby.iter().map(|&(i, w)| w * f(i)).sum::<f32>();
        let rugged_here = blend(&|i| self.rugged[i]);
        // Along the shore, brooks end where they meet the sea.
        let brook_inland = if brooks {
            smoothstep(0.3, 0.9, blend(&|i| self.landlocked[i]))
        } else {
            1.0
        };
        let (yield_here, brooks_flow) = if brooks { (blend(&|i| self.yields[i]).sqrt(), blend(&|i| self.wetness(i))) } else { (0.0, 0.0) };
        let near_ground = 1.0 - smoothstep(4.0e-6, 1.6e-5, pixel_rad);
        let brook_bite_m = lerp(BROOK_BITE_M, PLAIN_BITE_M, plains);
        let mut out = RiverSample { wade_m: -FAR_M, shoulder_m: -FAR_M, side_m: FAR_M, flat: plains, ..RiverSample::default() };
        let (mut weight_sum, mut soft_sum) = (0.0f32, 0.0f32);
        // Weights of the rivers that bring water here, share of it in a river & in the sea, and how much of it is theirs
        // rather than that of brooks
        let mut mouth = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        // From afar, the lines of the hydrology map leave the smallest rivers out: there would be one everywhere.
        let from_afar = self.from_afar(pixel_rad);
        let passed = if from_afar { (pixel_rad / (0.65 * self.cell_rad)).log2().max(0.0) } else { 0.0 };
        let mut sides = [Side::default(); 64];
        let mut seen_sides = 0;
        // The same for all rivers around
        let brook_size = (lerp(SIZE_BROOK.0, PLAIN_BROOK.0, plains), lerp(SIZE_BROOK.1, PLAIN_BROOK.1, plains));
        let ((low0, high0), (low1, high1)) = VALLEY_RISE;
        let low_rise = lerp(low0, low1, rugged_here);
        let high_rise = lerp(high0, high1, rugged_here) * (1.0 + 0.7 * capes).max(0.4);
        let mut meet = |(d, side, s): (f32, f32, Station), wet: f32| {
            // Sides of the valley, dry or not: mountains keep those of wetter ages, plains do not.
            // There, brooks only show once several springs have joined.
            let shown = smoothstep(brook_size.0, brook_size.1, s.flow);
            let erased = plains * (1.0 - shown * thawed);
            // The sides of a valley are laid back in full as soon as its bed is dug at all: a bed cut
            // in full between sides cut by half would be a trench.
            let slack = plains * (1.0 - smoothstep(0.0, 0.25, shown) * thawed);
            // The flat floor is as wide as the river wanders, ~15 times its width in its own silt.
            let flat = HALF_WIDTH * s.size * (2.0 + 8.0 * s.sinuous + 20.0 * s.plain) + 0.02 * VALLEY.1 * s.glacial;
            // Lakes fill the floor of their valley, with capes & coves.
            let pool = if s.pool > 0.0 { s.pool * (1.0 + 0.9 * capes).max(0.35) } else { 0.0 };
            let flat = flat.max(pool);
            let away = (d - flat).max(0.0);
            // Past the mouth there is only its water: the shore in front belongs to no valley. A wide river that meets
            // the coast at an angle still goes on along one of its banks.
            let ashore = 1.0 - smoothstep(0.68, 0.80, s.salt);
            if away < valley_reach && seen_sides < sides.len() && ashore > 0.5 {
                let high = lerp(high_rise, TROUGH_RISE, s.glacial);
                let run = away * self.radius_m;
                sides[seen_sides] = Side {
                    away,
                    from: p - s.pos,
                    bed_m: s.bed_m,
                    grip: 1.0 - slack,
                    // On plains, brooks follow the ground instead of holding it up.
                    lift: lerp(1.0, smoothstep(0.0035, 0.0085, s.flow), plains),
                    floor_m: s.bed_m + low_rise * run - sag(away, valley_reach, self.radius_m, low_rise) + lift_m - s.lift_m,
                    ceil_m: s.bed_m + high * run + 2.0 + beyond(away, valley_reach, self.radius_m) + lift_m - s.lift_m,
                    over_m: lift_m - s.lift_m,
                };
                seen_sides += 1;
            }

            if pool > 0.0 {
                out.pool = out.pool.max(((pool - d) / pixel_rad + 0.5).clamp(0.0, 1.0) * smoothstep(0.3, 1.2, pool / pixel_rad));
                let shore = 1.0 - smoothstep(pool, 1.25 * pool + 2.0 * pixel_rad, d);
                if shore > out.pool_shore {
                    (out.pool_shore, out.pool_m) = (shore, s.bed_m);
                }
            }

            // The sea floods the valleys of glaciers whatever the river that follows them.
            let flooded = smoothstep(80.0, 0.0, s.bed_m) * s.glacial;
            // Close to the ground, brooks can be followed up to their springs.
            // On plains, water & bed fade out together.
            let running = lerp(1.0, thawed, plains);
            let presence = shown.max(wet * near_ground * (1.0 - plains)) * running;
            // Beds are dug in full even where their water is too thin to be shown.
            let cut = smoothstep(0.0004, 0.0011, s.flow) * running * (1.0 - erased).powi(2);
            if presence.max(cut) <= 0.0 && flooded <= 0.0 {
                return;
            }
            // Threads of water inside the valley.
            // On plains they widen from nothing.
            let half_width = HALF_WIDTH * s.flow * lerp(1.0, shown.sqrt(), plains);
            // Most brooks around are too far to matter: only the distance to their bank is needed.
            if s.order <= CELL_ORDER && flooded <= 0.0 && s.glacial.max(s.plain).max(s.braided).max(s.flare) <= 0.0 {
                let width = 2.0 * half_width;
                let swing = width * (0.35 + MEANDER_SWING * s.sinuous.max(0.0));
                let belt = 1.3 * swing + 1.5 * width;
                // At least `(size / 0.008)^0.7`, for a few square roots.
                let small = (s.size / 0.008).min(1.0).sqrt();
                let valley = lerp(VALLEY.0, VALLEY.1, smoothstep(0.008, 0.05, s.size)) * small * small.sqrt().sqrt();
                let banks = 1.2 * swing + 5.0 * half_width + 6.0 * pixel_rad;
                let unseen_m = 600.0 * (1.0 - smoothstep(0.0, 0.4, presence));
                let side_m = (d - 0.45 * belt * (1.0 + 0.35 * capes)) * self.radius_m + unseen_m;
                if d > 1.01 * valley.max(1.7 * belt).max(1.8 * swing + 4.0 * half_width).max(banks).max(2.1 * pixel_rad) {
                    out.side_m = out.side_m.min(side_m);
                    if presence > 0.2 {
                        // As in `Channel::at`.
                        let seen = if nyquist > 0.0 { 1.0 - smoothstep(0.12, 0.40, pixel_rad / (MEANDER_LENGTH * width.max(MIN_WIDTH))) } else { 0.0 };
                        let (away, half) = if seen > 0.0 {
                            (d - 1.2 * (seen * width * (0.35 + MEANDER_SWING * s.sinuous)), half_width * (1.0 + 0.18 * capes))
                        } else {
                            (d, half_width)
                        };
                        let wade_m = (half - away) * self.radius_m;
                        if wade_m > out.wade_m {
                            (out.wade_m, out.half_m) = (wade_m, half * self.radius_m);
                        }
                    }
                    out.bite_m = out.bite_m.max(brook_bite_m);
                    out.dig_m = out.dig_m.max((2.0 * brook_bite_m).min(BROOK_BITE_M));
                    return;
                }
            }
            let channel = Channel::at(side * d, &s, half_width, pixel_rad, if nyquist > 0.0 { capes } else { 0.0 }, nyquist > 0.0);
            // Rivers thinner than a pixel stay visible, then fade out when seen from too far.
            let drawn = channel.half_width.max(0.55 * pixel_rad);
            let plume = presence;
            let (presence, cut) = (presence * ashore, cut * ashore);
            let visible = presence * smoothstep(FADE.0, FADE.1, channel.half_width / pixel_rad);
            let water = ((drawn - channel.away) / pixel_rad + 0.5).clamp(0.0, 1.0) * visible;
            if water > 0.3 || (s.salt > 0.0 && channel.away < 3.0 * drawn) {
                out.size = out.size.max(s.flow);
            }
            if s.order > CELL_ORDER && s.salt < 1.0 && plume > 0.0 {
                // Past its mouth it spreads & thins out, in a ragged plume.
                let salt = (s.salt + 1.6 * capes * s.salt * (1.0 - s.salt)).clamp(0.0, 1.0);
                let spread = smoothstep(0.1, 0.5, s.salt);
                let half = drawn * (1.0 + 3.0 * (s.salt - 0.5).max(0.0));
                let (from, to) = (lerp(1.0, 0.5, spread) * half, lerp(1.3, 1.6, spread) * half);
                if channel.away < to {
                    // The closest stretch counts most, without any seam from one to the next.
                    let fresh = (1.0 - salt) * (1.0 - smoothstep(from, to, channel.away));
                    let close = 1.0 / (channel.away / half + 0.05).powi(6);
                    mouth.0 += close;
                    mouth.1 += close * fresh;
                    // Upstream, the bays & lagoons it crosses are the sea's own.
                    mouth.2 += close * fresh * plume * smoothstep(0.0, 0.15, s.salt);
                }
                mouth.3 = mouth.3.max(water);
            }
            let wade_m = (channel.half_width - channel.away) * self.radius_m;
            if wade_m > out.wade_m && presence > 0.2 {
                (out.wade_m, out.half_m) = (wade_m, channel.half_width * self.radius_m);
            }
            let wade_m = (channel.crescent - channel.crescent_away) * self.radius_m;
            if channel.crescent > 0.0 && wade_m > out.wade_m && presence * s.inland > 0.2 {
                (out.wade_m, out.half_m) = (wade_m, channel.crescent * self.radius_m);
            }
            let large = smoothstep(0.0035, 0.0085, s.flow) * running * plains;
            if large > 0.0 {
                let dry_m = ((channel.away - channel.half_width) * self.radius_m).max(0.0);
                let shoulder_m = s.bed_m + 0.9 * smoothstep(0.0, 30.0, dry_m) - 0.012 * (dry_m - 200.0).max(0.0);
                out.shoulder_m = out.shoulder_m.max(shoulder_m - 400.0 * (1.0 - large));
            }
            // Rivers too small to be followed clear nothing.
            let corridor = 0.45 * channel.belt * (1.0 + 0.35 * capes);
            let unseen_m = 600.0 * (1.0 - smoothstep(0.0, 0.4, presence));
            out.side_m = out.side_m.min((d - corridor) * self.radius_m + unseen_m);
            out.water = out.water.max(water);
            out.oxbow = out.oxbow.max(channel.oxbow * presence * s.inland);
            let held = smoothstep(0.0, 0.3, cut).max(smoothstep(0.1, 0.4, flooded));
            // Brooks too thin to be seen must not flatten several pixels around them.
            let dug = cut * smoothstep(0.004, 0.030, channel.half_width / pixel_rad);
            let bedded = held * lerp(dug.max(smoothstep(0.018, 0.035, s.size)), visible.max(flooded), plains);
            // The ground follows the bed exactly under the water and just beside it.
            let bank = drawn + (0.8 * half_width).max(1.5 * pixel_rad);
            out.channel = out.channel.max(bedded * (1.0 - smoothstep(drawn + 0.8 * pixel_rad, bank + 0.8 * pixel_rad, channel.away)));

            let above = s.order - CELL_ORDER - passed;
            let line = (0.35 + 0.45 * above.max(0.0)) * pixel_rad;
            let line = ((line - channel.away) / pixel_rad + 0.5).clamp(0.0, 1.0) * presence * visible.max((above > 0.0) as u8 as f32);
            if line > 0.0 {
                out.line = out.line.max(line);
                out.order = out.order.max(s.order);
            }

            // Glaciers fill their whole valley, however small the river that follows them.
            let shaped = s.glacial.max(s.plain);
            let width = lerp(VALLEY.0, VALLEY.1, smoothstep(0.008, 0.05, s.size).max(0.45 * s.glacial))
                * (s.size / 0.008).min(1.0).powf(0.7).max(s.glacial);
            let width = lerp(width, (60.0 * half_width).min(2.4 * VALLEY.1), s.plain).max(1.6 * channel.belt).min(valley_cap);
            // Fjords narrow towards their head, with capes & coves on the way.
            // The valley above narrows down to that head, without a step.
            let deep = (-s.bed_m / FJORD_DEPTH_M).clamp(0.0, 1.0).sqrt();
            let fjord = lerp(FJORD.0, FJORD.1, deep) * (1.0 + 1.1 * capes).max(0.5);
            let width = lerp(width, fjord, flooded);
            // Flat floor below steep walls instead of a V.
            let floor = ((0.06 * s.glacial).max(0.45 * s.plain) * width).max(channel.belt.min(0.6 * width));
            // Near their springs, brooks hardly dent the ground.
            let dent = lerp(0.20, 1.0, smoothstep(0.0006, 0.0070, s.size)).max(flooded);
            // Valleys thinner than a pixel would look like canals.
            let shape = held * dent * (1.0 - smoothstep(floor, width, d));
            let valley = shape * smoothstep(2.5, 7.0, width / pixel_rad).max(flooded);
            out.inside = out.inside.max(held * (1.0 - smoothstep(floor, width, d)));
            out.valley = out.valley.max(valley);
            // What grows there has no straight edge.
            let ragged = d * (1.0 + 1.4 * capes).max(0.25);
            let grown = held * dent * (1.0 - smoothstep(floor, width, ragged)) * smoothstep(2.5, 7.0, width / pixel_rad).max(flooded);
            out.corridor = out.corridor.max(grown * smoothstep(0.003, 0.014, s.size));
            // Ground that floods have levelled, as wide as the river ever wanders.
            let flat = channel.belt.max(s.plain * 0.40 * width).max(1.2 * pixel_rad);
            out.floodplain = out.floodplain.max(bedded * (1.0 - smoothstep(flat, 1.7 * flat, d)));
            let rule = smoothstep(0.0035, 0.0085, lerp(s.size, s.flow, plains)).max(flooded);
            let level = 1.0 - smoothstep(flat, 1.7 * flat, d);
            let bed = 1.0 - smoothstep(drawn + 0.8 * pixel_rad, bank + 0.8 * pixel_rad, channel.away);
            out.firm = out.firm.max(rule * bedded * level.max(bed));
            out.bite_m = out.bite_m.max(brook_bite_m + 6000.0 * rule * rule * bedded * level.max(bed));
            out.dig_m = out.dig_m.max((2.0 * brook_bite_m).min(BROOK_BITE_M) + 6000.0 * rule * rule * valley);
            out.banks = out.banks.max(bedded * (20.0 * half_width / pixel_rad).min(1.0) * (1.0 - smoothstep(flat, 1.7 * flat, ragged)));
            out.gravel = out.gravel.max(channel.gravel * presence * s.inland);
            let gorge = (lerp(0.02, 0.30, shaped) * width, lerp(0.30, 0.75, shaped) * width);
            out.gorge = out.gorge.max(held * (1.0 - smoothstep(gorge.0, gorge.1, d)));
            // The closest river decides on the altitude: a tributary must not lift its trunk.
            let near = d / self.cell_rad;
            // Under its own water, the largest one does.
            // A river drawn wider than its valley, from afar, still sets the altitude of its bed.
            let shape = shape.max(0.01 * bedded * level.max(bed));
            let weight = shape / (near * near + 1e-5).powi(2) * (1.0 + water * (400.0 * s.size).powi(3));
            out.glacial += s.glacial * weight;
            out.plain += s.plain * weight;
            out.bed_m += s.bed_m * weight;
            let soft = shape / (near * near + 1e-3);
            out.valley_m += s.bed_m * soft;
            soft_sum += soft;
            out.inland += s.inland * weight;
            out.tidal += s.salt.max(0.5 * (1.0 - s.inland)) * weight;
            weight_sum += weight;
        };
        let ring = mesh.neighbors_of(center);
        for n in 0..if from_afar { 1 } else { 1 + ring.len() } {
            let cell = if n == 0 { center } else { ring[n - 1] as usize };
            let (offsets, listed) = if from_afar { (&self.far_offsets, true) } else { (&self.offsets, false) };
            for k in offsets[cell] as usize..offsets[cell + 1] as usize {
                let k = if listed { self.far[k] as usize } else { k };
                // Nothing below acts further than this: shores, fjords (up to 0.65 * 2.5 times the
                // widest valley), water, lines of the hydrology map.
                let reach = &self.bounds[k];
                let widest = ((1.0 + FLARE) * HALF_WIDTH * reach.size).max((0.55 + 0.45 * (reach.order - CELL_ORDER).max(0.0)) * pixel_rad) + pixel_rad;
                if !reach.may_reach(p, widest.max(1.65 * valley_cap)) {
                    continue;
                }
                let (away, at, frac, side) = self.lines[k].closest(&spot.fine);
                let stations = &self.reaches[k].stations;
                meet((away.sqrt(), side, Station::mix(&stations[at], &stations[at + 1], frac)), 0.0);
            }
        }
        if brooks {
            for &cell in std::iter::once(&(center as u32)).chain(mesh.neighbors_of(center)) {
                let cell = cell as usize;
                if !has_land(cell) || (mesh.positions[cell] - p).length() > 1.05 * self.cell_rad {
                    continue;
                }
                for (stream, line) in self.tree(mesh, cell).lines_around(p) {
                    let (best, at, frac, side) = line.closest(&spot.fine);
                    let (a, b) = (&stream.points[at], &stream.points[at + 1]);
                    meet((best.sqrt(), side, Station {
                        pos: a.pos + (b.pos - a.pos) * frac,
                        size: lerp(a.size, b.size, frac),
                        bed_m: lerp(a.bed_m, b.bed_m, frac),
                        inland: brook_inland,
                        glacial: 0.0,
                        plain: 0.0,
                        order: f32::from(stream.order).min(CELL_ORDER),
                        phase: lerp(a.phase, b.phase, frac),
                        sinuous: 0.8 - 0.8 * rugged_here,
                        braided: 0.0,
                        flare: 0.0,
                        wet: yield_here,
                        flow: lerp(a.size, b.size, frac) * yield_here,
                        pool: 0.0,
                        salt: 0.0,
                        loose: lerp(a.loose, b.loose, frac),
                        lift_m: lerp(a.lift_m, b.lift_m, frac),
                    }), brooks_flow);
                }
            }
        }
        if let Some(source) = rills.filter(|_| brooks && pixel_rad < RILL_PIXEL) {
            self.follow_rills(mesh, center, &spot, pixel_rad, source, plains, &mut out);
        }
        // The closest river rules: another one across the crest does not undermine it.
        let sides = &sides[..seen_sides];
        let nearest_m = sides.iter().map(|s| s.away).fold(f32::MAX, f32::min);
        if brooks {
            out.afar = (nearest_m / valley_reach).min(1.0);
        }
        if !sides.is_empty() {
            let lowest = |f: fn(&Side) -> f32| {
                sides.iter().map(|s| f(s) + 0.4 * (s.away - nearest_m) * self.radius_m).fold(FAR_M, f32::min)
            };
            let (grip, lift) = shared(sides, valley_reach);
            out.walls = Walls {
                // Far from any river, nothing holds mountains up any more.
                floor_m: lowest(|s| s.floor_m),
                ceil_m: lowest(|s| s.ceil_m),
                grip: grip * (1.0 - plains * smoothstep(0.08 * valley_reach, 0.40 * valley_reach, nearest_m)),
                lift: lift * (1.0 - plains * smoothstep(0.0, 0.06 * valley_reach, nearest_m)),
            };
            // Ravines & spurs: no hillside is a plane. The lower limit stays even, or it would dam rills.
            let run = (nearest_m * self.radius_m).min(SPURS_M);
            if run > 0.0 && plains < 1.0 {
                let n = spurs(meander, fine, self.radius_m, nyquist) * (1.0 - plains);
                out.walls.ceil_m += high_rise * run * if n > 0.0 { 1.1 * n } else { 0.75 * n };
                out.walls.ceil_m = out.walls.ceil_m.max(out.walls.floor_m + 2.0);
            }
            let divide_m = divide_m(sides, self.radius_m, high_rise);
            if divide_m < out.walls.ceil_m {
                out.walls.ceil_m = divide_m;
                out.walls.floor_m = out.walls.floor_m.min(divide_m - 2.0);
            }
        }
        if weight_sum > 0.0 {
            out.bed_m /= weight_sum;
            out.graded_m = out.bed_m;
            out.valley_m /= soft_sum.max(1e-12);
            out.inland /= weight_sum;
            out.tidal /= weight_sum;
            out.glacial /= weight_sum;
            out.plain /= weight_sum;
        }
        if mouth.0 > 0.0 {
            out.fresh = mouth.2 / mouth.0;
            if mouth.3 > 0.0 && mouth.3 >= out.water {
                out.salt = (1.0 - mouth.1 / mouth.0).clamp(0.0, 1.0);
            }
        }
        let edge = |p: Vec3| ragged_edge(meander, p, self.cell_rad.max(BROAD_RAD), nyquist);
        let mut seen = |cell: usize| {
            for &k in &self.delta_of[cell] {
                let (built, plain) = self.deltas[k as usize].cover(dir, edge);
                out.built = out.built.max(built);
                out.delta = out.delta.max(plain);
            }
        };
        seen(center);
        for &nb in mesh.neighbors_of(center) {
            seen(nb as usize);
        }
        out
    }

    /// Adds the rills around a point.
    fn follow_rills(&self, mesh: &SphereMesh, center: usize, spot: &Spot, pixel_rad: f32, source: RillSource, plains: f32, out: &mut RiverSample) {
        let p = spot.near;
        let (mut nearest, mut sides, mut count, mut hilly) = (f32::MAX, [Side::default(); 48], 0, 0.0f32);
        // Rivers shape their own banks & beaches.
        let beach = out.wade_m > -2.4 * (0.6 + 0.35 * out.half_m);
        let shore = 40.0 * (1.0 - smoothstep(0.0, 1.0, -out.wade_m / (0.8 * out.half_m + 6.0)));
        self.each_spring(mesh, p, center, &mut |cell, spring| {
            source(cell, spring, &mut |rills| {
                for (stream, line) in rills.tree.lines_around(p) {
                    let (best, at, frac, _) = line.closest(&spot.fine);
                    let away = best.sqrt();
                    if away > RILL_REACH || count == sides.len() {
                        continue;
                    }
                    let (a, b) = (&stream.points[at], &stream.points[at + 1]);
                    let (size, bed_m) = (lerp(a.size, b.size, frac), lerp(a.bed_m, b.bed_m, frac));
                    let half_width = HALF_WIDTH * size;
                    let run = (away - 1.5 * half_width).max(0.0) * self.radius_m;
                    let slack = |from: f32| 0.7 * (away - from * RILL_REACH).max(0.0) * self.radius_m;
                    sides[count] = Side {
                        away,
                        from: Vec3::default(),
                        bed_m,
                        // On plains, rills are mere threads of water.
                        grip: 1.0 - plains,
                        lift: 1.0,
                        floor_m: bed_m + lerp(0.004, 0.05, rills.rugged) * run,
                        ceil_m: bed_m + 0.4 + lerp(RAVINE_RISE.0, RAVINE_RISE.1, rills.rugged) * run + slack(0.25),
                        over_m: 0.0,
                    };
                    count += 1;
                    nearest = nearest.min(away);
                    hilly = hilly.max(rills.rugged);
                    let visible = rills.wet * (1.0 - plains) * smoothstep(3.0 * FADE.0, 3.0 * FADE.1, half_width / pixel_rad);
                    let drawn = half_width.max(0.5 * pixel_rad);
                    let water = ((drawn - away) / pixel_rad + 0.5).clamp(0.0, 1.0) * visible;
                    out.rill = out.rill.max(water);
                    let wade_m = (half_width - away) * self.radius_m;
                    if wade_m > out.wade_m && !beach && rills.wet * (1.0 - plains) > 0.2 {
                        (out.wade_m, out.half_m) = (wade_m, half_width * self.radius_m);
                    }
                    if water > 0.3 && out.size == 0.0 {
                        (out.size, out.order) = (size, 1.0);
                    }
                }
            });
        });
        if count > 0 {
            let lowest = |f: fn(&Side) -> f32| {
                sides[..count].iter().map(|s| f(s) + 0.5 * (s.away - nearest) * self.radius_m).fold(FAR_M, f32::min)
            };
            // Hillsides go on down past the rill: its lower bank is only a few steps wide.
            let let_go = lerp(0.10, 1.5, hilly) * (nearest - 0.10 * RILL_REACH).max(0.0) * self.radius_m + shore;
            out.ravine = Walls { floor_m: lowest(|s| s.floor_m) - let_go, ceil_m: lowest(|s| s.ceil_m) + shore, grip: shared(&sides[..count], RILL_REACH).0 * (1.0 - smoothstep(0.6 * RILL_REACH, RILL_REACH, nearest)), lift: 1.0 };
        }
    }

    fn near_delta(&self, mesh: &SphereMesh, cell: usize) -> bool {
        !self.delta_of[cell].is_empty()
            || mesh.neighbors_of(cell).iter().any(|&nb| !self.delta_of[nb as usize].is_empty())
    }

    fn for_each_near<'a>(&'a self, mesh: &SphereMesh, cell: usize, mut f: impl FnMut(&'a Reach)) {
        let mut visit = |i: usize| {
            for reach in &self.reaches[self.offsets[i] as usize..self.offsets[i + 1] as usize] {
                f(reach);
            }
        };
        visit(cell);
        for &nb in mesh.neighbors_of(cell) {
            visit(nb as usize);
        }
    }

    /// Whether pixels are so wide that a river may lie beyond the cells next door.
    #[inline]
    fn from_afar(&self, pixel_rad: f32) -> bool {
        !self.far_offsets.is_empty() && pixel_rad > 0.75 * self.cell_rad
    }

    fn any_within(&self, mesh: &SphereMesh, p: Vec3, cell: usize, radius: f32, pixel_rad: f32) -> bool {
        let at = [p.x, p.y, p.z].map(f64::from);
        let within = |k: usize| self.bounds[k].may_reach(p, radius) && self.lines[k].closest(&at).0.sqrt() < radius;
        if self.from_afar(pixel_rad) {
            return self.far[self.far_offsets[cell] as usize..self.far_offsets[cell + 1] as usize].iter().any(|&k| within(k as usize));
        }
        let near = |i: usize| (self.offsets[i] as usize..self.offsets[i + 1] as usize).any(within);
        near(cell) || mesh.neighbors_of(cell).iter().any(|&nb| near(nb as usize))
    }
}

/// Lists the rivers that matter around each cell of a fine mesh when pixels are wider than cells: the further, the
/// larger they are.
fn main_rivers(mesh: &SphereMesh, offsets: &[u32], bounds: &[Bounds]) -> (Vec<u32>, Vec<u32>) {
    let mut pairs: Vec<(u32, u32)> = (0..mesh.cell_count())
        .into_par_iter()
        .flat_map_iter(|i| {
            let mut out = Vec::new();
            let mut around = Vec::new();
            for k in offsets[i]..offsets[i + 1] {
                let order = bounds[k as usize].order - CELL_ORDER + fine_orders(mesh.avg_edge_rad);
                let rings = match order as u32 { 0..=2 => continue, 3 => 2, 4 => 3, 5 => 4, 6 => 5, _ => 7 };
                if around.len() <= rings {
                    around.resize(rings + 1, Vec::new());
                }
                if around[rings].is_empty() {
                    around[rings] = near_cells(mesh, i, rings);
                }
                out.extend(around[rings].iter().map(|&c| (c as u32, k)));
            }
            out
        })
        .collect();
    pairs.par_sort_unstable();
    let mut starts = vec![0u32; mesh.cell_count() + 1];
    pairs.iter().for_each(|p| starts[p.0 as usize + 1] += 1);
    for i in 1..starts.len() {
        starts[i] += starts[i - 1];
    }
    (starts, pairs.into_iter().map(|p| p.1).collect())
}

/// Noise that gives the front of deltas its bays & points.
fn ragged_edge(meander: &Noise3D, p: Vec3, cell_rad: f32, nyquist: f32) -> f32 {
    meander.fbm_band(p + Vec3::new(3.1, 0.7, 12.4), 5, 9.0 / cell_rad, 2.1, 0.55, nyquist)
}

/// Shift from a point of the map to the one where its rivers are looked up.
fn bend(cell_rad: f32, meander: &Noise3D, dir: Vec3, exact: Option<[f64; 3]>, nyquist: f32) -> Vec3 {
    bend_and(cell_rad, meander, dir, exact, nyquist, (dir, 0, 1.0, 2.0, 0.5)).0
}

/// The same with `other`, one more band of the
/// same noise (see `Noise3D::fbm_bands`), whose value comes second at hardly any cost.
fn bend_and(cell_rad: f32, meander: &Noise3D, dir: Vec3, exact: Option<[f64; 3]>, nyquist: f32, other: (Vec3, u32, f32, f32, f32)) -> (Vec3, f32) {
    let (freq, fine) = bend_freqs(cell_rad);
    let (bends, value) = if let Some(at) = exact {
        // The same sum, octave by octave in double precision.
        let bend = |o: Vec3| {
            let at = [at[0] + f64::from(o.x), at[1] + f64::from(o.y), at[2] + f64::from(o.z)];
            let band = |octaves: i32, first: f32, gain: f32| {
                let norm = (1.0 - gain.powi(octaves)) / (1.0 - gain);
                let freq: [f32; 8] = std::array::from_fn(|k| first * 2.13f32.powi(k as i32));
                let fade = |f: f32| if f > 0.5 * nyquist { ((nyquist - f) / (0.5 * nyquist)).max(0.0) } else { 1.0 };
                let count = (0..octaves as usize).take_while(|&k| fade(freq[k]) > 0.0).count();
                let n = meander.sample_fine(at, &freq, count);
                (0..count).map(|k| n[k] * gain.powi(k as i32) * fade(freq[k])).sum::<f32>() / norm
            };
            band(7, freq, 0.48) + if nyquist <= fine { 0.0 } else { 0.0030 * band(4, fine, 0.38) }
        };
        (APART.map(bend), meander.fbm_bands([other], nyquist)[0])
    } else {
        let [wide, thin] = [(7, freq, 0.48), (4, fine, 0.38)].map(|(octaves, first, gain)| APART.map(|o| (dir + o, octaves, first, 2.13, gain)));
        if nyquist <= fine {
            let [x, y, z, value] = meander.fbm_bands([wide[0], wide[1], wide[2], other], nyquist);
            ([x, y, z], value)
        } else {
            let [x, y, z, a, b, c, value] = meander.fbm_bands([wide[0], wide[1], wide[2], thin[0], thin[1], thin[2], other], nyquist);
            ([x + 0.0030 * a, y + 0.0030 * b, z + 0.0030 * c], value)
        }
    };
    (shift(cell_rad, dir, bends), value)
}

/// Where the noise of the bends is looked up for each axis
const APART: [Vec3; 3] = [Vec3::new(2.3, 9.4, 5.1), Vec3::new(8.7, 3.2, 1.6), Vec3::new(4.9, 6.8, 10.2)];

/// Frequencies of the first bends of the valley, and of the finest ones.
fn bend_freqs(cell_rad: f32) -> (f32, f32) {
    // Bends of the valley: look the river up at a slightly displaced point. Each octave bends
    // less than the previous one, otherwise the course would fold over itself and pinch off.
    let freq = 1.1 / cell_rad;
    // Finer & gentler bends, down to ~30 m, only shape brooks & rills.
    (freq, freq * 2.13f32.powi(7))
}

/// How far the noise moves courses, and at most (cells)
const BEND: f32 = 0.26;
const MAX_BEND: f32 = 0.17;

/// Shift at `dir` that these values of the noise make.
fn shift(cell_rad: f32, dir: Vec3, bends: [f32; 3]) -> Vec3 {
    let max_bend = MAX_BEND * cell_rad;
    let mut offset = Vec3::new(bends[0], bends[1], bends[2]) * (BEND * cell_rad);
    // Stay on the sphere: a vertical shift would count as distance and pinch rivers off.
    offset = offset - dir * offset.dot(dir);
    let len = offset.length();
    if len > max_bend {
        offset = offset * (max_bend / len);
    }
    offset
}

/// Where the point `pos` of a course is drawn on the map.
fn drawn_at(cell_rad: f32, meander: &Noise3D, pos: Vec3, nyquist: f32) -> Vec3 {
    let mut at = pos;
    for _ in 0..TURNS {
        let step = (pos - bend(cell_rad, meander, at, None, nyquist) - at) * 0.8;
        at = (at + step).normalize();
        if step.length_sq() < CLOSE {
            break;
        }
    }
    at
}

/// Most steps of `drawn_at`, and the square of the last one (~1 m).
const TURNS: usize = 12;
const CLOSE: f32 = 2.5e-14;

/// `drawn_at` for many points, eight at a time: each lane takes the next one as soon as it is done with its own.
fn drawn_all(cell_rad: f32, meander: &Noise3D, points: &mut [Vec3], nyquist: f32) {
    let (freq, fine) = bend_freqs(cell_rad);
    if nyquist > fine {
        return points.iter_mut().for_each(|p| *p = drawn_at(cell_rad, meander, *p, nyquist));
    }
    let dot = |a: [Lanes; 3], b: [Lanes; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut bends = meander.trio(APART, 7, freq, 2.13, 0.48, nyquist);
    let most = Lanes::of(MAX_BEND * cell_rad);
    // Lanes without any point turn on the spot.
    let (mut from, mut at) = ([Lanes::of(1.0); 3], [Lanes::of(1.0); 3]);
    let (mut own, mut turns, mut next, mut left) = ([usize::MAX; LANES], [0; LANES], 0, points.len());
    while left > 0 {
        for k in 0..LANES {
            if own[k] == usize::MAX && next < points.len() {
                let p = points[next];
                for (d, c) in [p.x, p.y, p.z].into_iter().enumerate() {
                    (from[d].0[k], at[d].0[k]) = (c, c);
                }
                (own[k], turns[k], next) = (next, 0, next + 1);
            }
        }
        // As in `shift`
        let offset = bends(&at.map(|c| c.0)).map(|n| Lanes(n) * Lanes::of(BEND * cell_rad));
        let up = dot(offset, at);
        let offset: [Lanes; 3] = std::array::from_fn(|d| offset[d] - at[d] * up);
        let len = dot(offset, offset).sqrt();
        let offset = offset.map(|c| most.below(len, c * (most / len), c));
        // As in `drawn_at`
        let step: [Lanes; 3] = std::array::from_fn(|d| (from[d] - offset[d] - at[d]) * Lanes::of(0.8));
        let to: [Lanes; 3] = std::array::from_fn(|d| at[d] + step[d]);
        let inv = Lanes::of(1.0) / dot(to, to).sqrt();
        at = to.map(|c| c * inv);
        let moved = dot(step, step);
        for k in 0..LANES {
            turns[k] += 1;
            if own[k] != usize::MAX && (moved.0[k] < CLOSE || turns[k] == TURNS) {
                points[own[k]] = Vec3::new(at[0].0[k], at[1].0[k], at[2].0[k]);
                (own[k], left) = (usize::MAX, left - 1);
            }
        }
    }
}

/// How many rings of cells around it decide on the ground at the river of a cell, on its course, and on its way through
/// the last cell before the sea: more than what `Shore` looks at. For a delta & the mouths beside it, rings of ~60 km.
const GROUND_RINGS: u8 = 4;
const LAY_RINGS: u8 = 5;
const END_RINGS: u8 = 10;
const DELTA_RINGS: u8 = 16;

/// Cells whose points are drawn together
const BLOCK: usize = 128;

/// Finest bends of rivers (cycles per radian) that matter to find the shore, for them & for brooks.
const COURSE_NYQUIST: f32 = 10_000.0;
const BROOK_NYQUIST: f32 = 1_000.0;

/// Center of the course of rivers in a cell: they do not run through exact cell centers, which would
/// reveal the mesh. Closed lakes are centered on their cell.
fn node_of(mesh: &SphereMesh, i: usize, closed: bool) -> Vec3 {
    if closed {
        return mesh.positions[i];
    }
    let (east, north) = mesh.positions[i].tangent_basis();
    let a = hash01(i as u32) * std::f32::consts::TAU;
    let r = hash01(i as u32 ^ 0x9E37_79B9).sqrt() * 0.30 * mesh.avg_edge_rad;
    (mesh.positions[i] + east * (a.cos() * r) + north * (a.sin() * r)).normalize()
}

/// Cells within `rings` of a cell, itself first.
fn near_cells(mesh: &SphereMesh, cell: usize, rings: usize) -> Vec<usize> {
    let (mut out, mut first) = (vec![cell], 0);
    for _ in 0..rings {
        let last = out.len();
        for k in first..last {
            for &nb in mesh.neighbors_of(out[k]) {
                if !out.contains(&(nb as usize)) {
                    out.push(nb as usize);
                }
            }
        }
        first = last;
    }
    out
}

/// `steps + 1` points evenly spread along a line.
fn spread(line: &[Vec3], steps: usize) -> Vec<Vec3> {
    let mut at = vec![0.0f32];
    for w in line.windows(2) {
        at.push(at[at.len() - 1] + (w[1] - w[0]).length());
    }
    let total = at[at.len() - 1];
    let mut k = 0;
    (0..=steps)
        .map(|j| {
            let want = total * j as f32 / steps as f32;
            while k + 2 < line.len() && at[k + 1] < want {
                k += 1;
            }
            let t = ((want - at[k]) / (at[k + 1] - at[k]).max(1e-12)).clamp(0.0, 1.0);
            (line[k] + (line[k + 1] - line[k]) * t).normalize()
        })
        .collect()
}

/// Ways of the rivers `inflow` of a cell down to its shore, the largest first; those that come close to
/// another one join it. `start` tells where each enters, or rises, and its direction.
fn ways_down(shore: &Shore, inflow: &[usize], start: &dyn Fn(Option<usize>) -> (Vec3, Vec3), cell_rad: f32) -> Vec<Way> {
    let from: Vec<Option<usize>> = if inflow.is_empty() { vec![None] } else { inflow.iter().map(|&d| Some(d)).collect() };
    let mut ways: Vec<Way> = Vec::new();
    for from in from {
        let (at, along) = start(from);
        let Some(mut line) = shore.way_down(at, along) else { continue };
        let mut joins = None;
        // The first one it comes close to: no river goes through another one.
        let met = ways.iter().enumerate().filter_map(|(j, other)| {
            let far = |p: Vec3| other.line.iter().map(|&q| (q - p).length()).enumerate().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            let last = other.line.len() - 1;
            let within = |limit: f32| line.iter().enumerate().find_map(|(k, &p)| { let (q, d) = far(p); (d < limit * cell_rad).then_some((k, q)) });
            let (k, to) = within(if other.joins.is_none() { JOIN } else { TOUCH })?;
            // Confluences point downstream.
            let to = (to + 7).min(last);
            if to + 3 < last {
                return Some((k, j, to));
            }
            // Two mouths side by side, unless one is in the way of the other
            let (k, _) = within(TOUCH)?;
            (last > 8).then(|| (k, j, last - 4))
        }).min();
        if let Some((k, j, to)) = met {
            let other = &ways[j];
            line.truncate(k + 1);
            let (a, b, tail) = (line[k], other.line[to], (other.line[to] - other.line[to.saturating_sub(4)]).normalize());
            let via = b - tail * (0.45 * (b - a).length());
            line.extend((1..=6).map(|t| bend_at(a, via, b, t as f32 / 6.0).normalize()));
            joins = Some((j, to as f32 / (other.line.len() - 1) as f32));
        }
        let tail = line[line.len() - 1];
        let along = (tail - line[line.len().saturating_sub(5)]).normalize();
        let beyond = if joins.is_none() { shore.out_at_sea(tail, along, 0.06 * cell_rad) } else { tail };
        ways.push(Way { from, line, joins, beyond });
    }
    ways
}

/// What a way & all those that flow into it bring, for a quantity known by cell.
fn brought(ways: &[Way], way: usize, of: &[f32]) -> f32 {
    let own = ways[way].from.map_or(0.0, |d| of[d]);
    own + (way + 1..ways.len()).filter(|&m| ways[m].joins.is_some_and(|(to, _)| to == way)).map(|m| brought(ways, m, of)).sum::<f32>()
}

/// Rivers whose course meets the drawn sea before their last cell end there: they flow into the sea
/// next to them, and what lies further downstream only keeps the water of its own rain & tributaries.
pub fn end_at_the_shore(mesh: &SphereMesh, h: &[f32], coast: &Coast, traces: &ErosionTraces, water: &mut WaterBalance) -> usize {
    let cell_rad = mesh.avg_edge_rad;
    let mut ended = 0;
    // Ending a river makes another one the largest further down.
    for _ in 0..4 {
        let (receiver, flow) = (&water.drainage.receiver, &water.discharge);
        let main = |i: usize| {
            let donors = || mesh.neighbors_of(i).iter().map(|&nb| nb as usize).filter(|&d| receiver[d] as usize == i && flow[d].sqrt() > SIZE_DRY);
            let most = donors().map(|d| flow[d]).fold(0.0, f32::max);
            let mut largest = donors().filter(|&d| flow[d] == most);
            // The first in order, in the rare cases where several are as large.
            match (largest.next(), largest.next()) {
                (Some(_), Some(_)) => water.drainage.order.iter().map(|&c| c as usize).find(|&c| receiver[c] as usize == i && flow[c] == most),
                (one, _) => one,
            }
        };
        let node = |i: usize| node_of(mesh, i, receiver[i] as usize == i);
        let met: Vec<(usize, usize)> = water.drainage.order
            .par_iter()
            .filter_map(|&c| {
                let i = c as usize;
                let r = receiver[i] as usize;
                let seas = || mesh.neighbors_of(i).iter().map(|&nb| nb as usize).filter(|&nb| h[nb] <= 0.0);
                let fjord = traces.glacial[i] > 0.35;
                if r == i || h[r] <= 0.0 || fjord || seas().next().is_none() || water.lakes.lake_at(i).is_some() || water.discharge[i].sqrt() <= SIZE_DRY {
                    return None;
                }
                let (at, to) = (node(i), (node(i) + node(r)) * 0.5);
                let from = main(i).map_or(at, |d| (node(d) + at) * 0.5);
                let course = (0..=12).map(|k| drawn_at(cell_rad, &coast.meander, bend_at(from, at, to, k as f32 / 12.0).normalize(), COURSE_NYQUIST));
                let wet: Vec<Vec3> = course.filter(|&p| coast.ground_m(mesh, p, i) <= 0.0).collect();
                if wet.is_empty() {
                    return None;
                }
                let shore = Shore::around(coast, mesh, i);
                let first = wet.into_iter().find(|&p| shore.is_sea(p))?;
                seas().min_by(|&a, &b| (mesh.positions[a] - first).length_sq().total_cmp(&(mesh.positions[b] - first).length_sq())).map(|sea| (i, sea))
            })
            .collect();
        if met.is_empty() {
            break;
        }
        ended += met.len();
        for (i, sea) in met {
            let flow = water.discharge[i];
            let mut at = water.drainage.receiver[i] as usize;
            water.drainage.receiver[i] = sea as u32;
            while h[at] > 0.0 {
                water.discharge[at] = (water.discharge[at] - flow).max(0.0);
                let next = water.drainage.receiver[at] as usize;
                if next == at {
                    break;
                }
                at = next;
            }
        }
    }
    ended
}

/// Point at `t` of the quadratic curve from `a` to `b` bending towards `via`.
#[inline]
fn bend_at(a: Vec3, via: Vec3, b: Vec3, t: f32) -> Vec3 {
    a * ((1.0 - t) * (1.0 - t)) + via * (2.0 * t * (1.0 - t)) + b * (t * t)
}

/// Way of a river that leaves `from` along `heading` & meets another one at `to`, where that one flows along `trunk`:
/// it comes from its left (`side` = 1) or its right (-1), at an acute angle that points downstream.
#[derive(Clone, Copy)]
struct Joining([Vec3; 4]);

impl Joining {
    fn new(from: Vec3, heading: Vec3, to: Vec3, trunk: Vec3, side: f32) -> Self {
        let far = (to - from).length();
        Self([from, from + heading * (0.25 * far), to + Self::upstream(to, trunk, side) * (0.40 * far), to])
    }

    /// Where the newcomer comes from, seen from the confluence.
    fn upstream(to: Vec3, trunk: Vec3, side: f32) -> Vec3 {
        let left = to.cross(trunk).normalize();
        left * (side * (1.0 - MEETING * MEETING).sqrt()) - trunk * MEETING
    }

    fn at(&self, t: f32) -> Vec3 {
        let [a, b, c, d] = self.0;
        let u = 1.0 - t;
        (a * (u * u * u) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * (t * t * t)).normalize()
    }

    /// `at` the first 12ths of `part` of the way, several at a time.
    fn along(&self, part: f32) -> [Vec3; 13] {
        let blocks: [[Lanes; 3]; 2] = std::array::from_fn(|block| {
            let t = Lanes(std::array::from_fn(|k| part * (block * LANES + k) as f32 / 12.0));
            let (u, three) = (Lanes::of(1.0) - t, Lanes::of(3.0));
            let shares = [u * u * u, three * u * u * t, three * u * t * t, t * t * t];
            let axis = |of: fn(Vec3) -> f32| {
                let [a, b, c, d] = std::array::from_fn(|k| Lanes::of(of(self.0[k])) * shares[k]);
                a + b + c + d
            };
            let p = [axis(|p| p.x), axis(|p| p.y), axis(|p| p.z)];
            let inv = Lanes::of(1.0) / (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            p.map(|c| c * inv)
        });
        std::array::from_fn(|k| { let [x, y, z] = blocks[k / LANES].map(|c| c.0[k % LANES]); Vec3::new(x, y, z) })
    }

    fn length(&self) -> f32 {
        self.along(1.0).windows(2).map(|w| (w[1] - w[0]).length()).sum()
    }

    /// How many times it crosses a line before its end.
    fn crosses(&self, line: &[Vec3]) -> usize {
        cuts(&self.along(0.98), line)
    }
}

/// How many times two lines close to each other cross.
fn cuts(a: &[Vec3], b: &[Vec3]) -> usize {
    let mid = a[0];
    let (east, north) = mid.normalize().tangent_basis();
    let flat = |p: Vec3| ((p - mid).dot(east), (p - mid).dot(north));
    let turn = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let mut count = 0;
    // As many pieces of `b` at a time as fit in the lanes, whose last point starts the next ones
    for first in (0..b.len().saturating_sub(1)).step_by(LANES - 1) {
        let w: [(f32, f32); LANES] = std::array::from_fn(|k| flat(b[(first + k).min(b.len() - 1)]));
        let (x, y) = (Lanes(w.map(|w| w.0)), Lanes(w.map(|w| w.1)));
        let mut v = flat(mid);
        for &next in &a[1..] {
            let (from, to) = (v, flat(next));
            let sides = Lanes::of(to.0 - from.0) * (y - Lanes::of(from.1)) - Lanes::of(to.1 - from.1) * (x - Lanes::of(from.0));
            count += (0..LANES - 1).filter(|&k| sides.0[k] * sides.0[k + 1] < 0.0 && turn(w[k], w[k + 1], from) * turn(w[k], w[k + 1], to) < 0.0).count();
            v = to;
        }
    }
    count
}

/// Length of the last stretch of a river before its confluence, where it stops wandering: past the bends of both.
pub(crate) fn calm_rad(trunk_flow: f32, own_flow: f32) -> f32 {
    2.0 * HALF_WIDTH * (CALM_WIDTHS.0 * trunk_flow + CALM_WIDTHS.1 * own_flow)
}

/// Places where a river may meet another one: the first of them, & how far apart they are along the reach.
const PLACES: usize = 20;
const FIRST_PLACE: f32 = 0.16;
const PLACE_STEP: f32 = 0.04;

const fn place(k: usize) -> f32 {
    FIRST_PLACE + PLACE_STEP * k as f32
}

/// What it costs for a river to come in at the second place, when the one above it comes in at the first.
const SIDE_BY_SIDE: [[f32; PLACES]; PLACES] = {
    /// Best distance between two confluences, along the reach
    const APART: f32 = 0.14;
    let mut out = [[0.0; PLACES]; PLACES];
    let mut k = 0;
    while k < PLACES * PLACES {
        let (above, below) = (k / PLACES, k % PLACES);
        let close = 1.0 - (place(below) - place(above)) / APART;
        out[above][below] = if below < above { f32::INFINITY } else if close > 0.0 { 30.0 * close } else { 0.0 };
        k += 1;
    }
    out
};

/// Where rivers that come from one side of `stem` meet it, the one that enters furthest upstream first: each is
/// given by its start & its heading. Going down in the same order, they never cross each other.
fn confluences(stem: &Reach, side: f32, comers: &[(Vec3, Vec3)], fjord: bool, cell_rad: f32) -> Vec<f32> {
    /// For one of them, what each place costs, whether that is sure, the least for it & all those above, and where the one
    /// just above then comes in
    struct Comer {
        own: [f32; PLACES],
        sure: [bool; PLACES],
        all: [f32; PLACES],
        above: [u32; PLACES],
    }
    if comers.is_empty() {
        return Vec::new();
    }
    let line = stem.stations.map(|s| s.pos);
    let bends: [(usize, f32); PLACES] = std::array::from_fn(|k| stem.bend_near(place(k), side));
    // The sea only fills the lower half of the first cell of a fjord.
    let sunk = |k: usize| if fjord && place(k) < 0.5 { 100.0 } else { 0.0 };
    let cost = |(from, heading): (Vec3, Vec3), k: usize| -> f32 {
        let (at, trunk) = stem.at_bend(bends[k]);
        let way = Joining::new(from, heading, at, trunk, side);
        let straight = (from - at).normalize();
        let bent = |a: Vec3| 1.0 - a.dot(straight);
        2.0 * bent(Joining::upstream(at, trunk, side)) + 0.7 * bent(heading * -1.0) + 0.6 * way.length() / cell_rad + 20.0 * way.crosses(&line) as f32 + sunk(k)
    };
    // That takes long, and few places are worth it. For all of them, first comes the least that it can be: for a way through
    // no river, straight on both sides of its middle, less what rounding errors & the curve of the planet may change.
    let dot = |a: [Lanes; 3], b: [Lanes; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let all = |v: Vec3| [v.x, v.y, v.z].map(Lanes::of);
    let pieces: [(Vec3, Vec3); PIECES] = std::array::from_fn(|k| (line[k + 1] - line[k], (line[k + 1] - line[k]).normalize()));
    let meetings: [([Lanes; 3], [Lanes; 3]); PLACES.div_ceil(LANES)] = std::array::from_fn(|block| {
        let of: [(Vec3, Vec3); LANES] = std::array::from_fn(|k| {
            let (piece, frac) = bends[(block * LANES + k).min(PLACES - 1)];
            let (at, trunk) = (line[piece] + pieces[piece].0 * frac, pieces[piece].1);
            (at, Joining::upstream(at, trunk, side))
        });
        ([of.map(|m| m.0.x), of.map(|m| m.0.y), of.map(|m| m.0.z)].map(Lanes), [of.map(|m| m.1.x), of.map(|m| m.1.y), of.map(|m| m.1.z)].map(Lanes))
    });
    let mut all_comers: Vec<Comer> = comers.iter().map(|&(from, heading)| {
        let mut own = [0.0; PLACES];
        for (own, &(at, upstream)) in own.chunks_mut(LANES).zip(&meetings) {
            let (from, heading) = (all(from), all(heading));
            let away: [Lanes; 3] = std::array::from_fn(|d| from[d] - at[d]);
            let far = dot(away, away).sqrt();
            let bent = Lanes::of(2.7) - (Lanes::of(2.0) * dot(upstream, away) - Lanes::of(0.7) * dot(heading, away)) / far;
            // From the points of `Joining`: how far its middle lies from that of a straight way
            let aside: [Lanes; 3] = std::array::from_fn(|d| far * (Lanes::of(3.0 / 32.0) * heading[d] + Lanes::of(0.15) * upstream[d]));
            let halves = [-0.5, 0.5].map(|half| { let way: [Lanes; 3] = std::array::from_fn(|d| aside[d] + Lanes::of(half) * away[d]); dot(way, way).sqrt() });
            let least = bent + Lanes::of(0.6 / cell_rad) * (halves[0] + halves[1]) - Lanes::of(1.5e-6) / far - Lanes::of(5e-4);
            own.copy_from_slice(&least.0[..own.len()]);
        }
        // Nothing is known of a place right where it comes from.
        Comer { own: std::array::from_fn(|k| own[k].max(-1e30) + sunk(k)), sure: [false; PLACES], all: [0.0; PLACES], above: [0; PLACES] }
    }).collect();
    let mut changed = 0;
    loop {
        for n in changed..all_comers.len() {
            let (above, comer) = all_comers.split_at_mut(n);
            let (Some(above), comer) = (above.last(), &mut comer[0]) else {
                comer[0].all = comer[0].own;
                continue;
            };
            let (mut least, mut at) = ([f32::INFINITY; PLACES], [0u32; PLACES]);
            for (j, beside) in SIDE_BY_SIDE.iter().enumerate() {
                for k in 0..PLACES {
                    let sum = above.all[j] + beside[k];
                    at[k] = if sum < least[k] { j as u32 } else { at[k] };
                    least[k] = if sum < least[k] { sum } else { least[k] };
                }
            }
            comer.all = std::array::from_fn(|k| comer.own[k] + least[k]);
            comer.above = at;
        }
        let last = &all_comers[all_comers.len() - 1].all;
        let mut k = (0..PLACES).min_by(|&a, &b| last[a].total_cmp(&last[b])).unwrap();
        let mut out = vec![0.0; comers.len()];
        changed = usize::MAX;
        for (n, comer) in all_comers.iter_mut().enumerate().rev() {
            if !std::mem::replace(&mut comer.sure[k], true) {
                comer.own[k] = cost(comers[n], k);
                changed = n;
            }
            out[n] = place(k);
            k = comer.above[k] as usize;
        }
        // All that the best places cost is sure, and the others cost more.
        if changed == usize::MAX {
            return out;
        }
    }
}

/// Strahler order of the cells that have a river, 0 elsewhere.
fn strahler_orders(mesh: &SphereMesh, net: &Drainage, land: &[u32], awaited: &[AtomicU8], has_river: impl Fn(usize) -> bool + Sync) -> Vec<u8> {
    let orders: Vec<AtomicU8> = zeros(net.receiver.len());
    down_rivers(net, land, awaited, |i| {
        if !has_river(i) {
            return;
        }
        // Highest order among tributaries, and how many have it.
        let (mut top, mut count) = (0, 0);
        for order in net.donors(mesh, i).map(|d| orders[d].load(Relaxed)) {
            (top, count) = match order.cmp(&top) {
                std::cmp::Ordering::Greater => (order, 1),
                std::cmp::Ordering::Equal => (top, count + 1),
                std::cmp::Ordering::Less => (top, count),
            };
        }
        orders[i].store(if count >= 2 { top + 1 } else { top.max(1) }, Relaxed);
    });
    orders.into_iter().map(AtomicU8::into_inner).collect()
}

/// Cells that flow into each one, in the order of `Drainage::order`.
struct Donors {
    /// Those of cell `i` are `cells[starts[i]..starts[i + 1]]`.
    starts: Vec<u32>,
    cells: Vec<u32>,
}

impl Donors {
    /// Those for which `flows` is true
    fn of(mesh: &SphereMesh, net: &Drainage, flows: impl Fn(usize) -> bool + Sync) -> Self {
        const RUN: usize = 4096;
        let n = net.receiver.len();
        let runs: Vec<(Vec<u32>, Vec<u8>)> = (0..n.div_ceil(RUN)).into_par_iter().map(|run| {
            let (mut cells, mut counts) = (Vec::new(), Vec::with_capacity(RUN));
            for i in run * RUN..n.min((run + 1) * RUN) {
                let before = cells.len();
                cells.extend(net.donors(mesh, i).filter(|&d| flows(d)).map(|d| d as u32));
                counts.push((cells.len() - before) as u8);
            }
            (cells, counts)
        }).collect();
        let mut starts = Vec::with_capacity(n + 1);
        starts.push(0);
        runs.iter().flat_map(|r| &r.1).for_each(|&count| starts.push(starts[starts.len() - 1] + u32::from(count)));
        Self { starts, cells: runs.iter().flat_map(|r| &r.0).copied().collect() }
    }
}

impl std::ops::Index<usize> for Donors {
    type Output = [u32];
    fn index(&self, i: usize) -> &[u32] {
        &self.cells[self.starts[i] as usize..self.starts[i + 1] as usize]
    }
}

impl Reach {
    /// Quadratic curve from `a` to `b` bending towards `via`.
    fn curve(a: Station, via: Vec3, b: Station) -> Self {
        let stations = std::array::from_fn(|k| {
            let t = k as f32 / PIECES as f32;
            let pos = bend_at(a.pos, via, b.pos, t);
            Station { pos: pos.normalize(), ..Station::mix(&a, &b, t) }
        });
        let mid = (a.pos + b.pos) * 0.5;
        let radius = stations.iter().map(|s| (s.pos - mid).length()).fold(0.0, f32::max);
        Self { stations, bounds: Bounds { mid, radius, size: a.size.max(b.size), order: a.order.max(b.order) } }
    }

    /// Reach through `PIECES + 1` known stations.
    fn along(stations: &[Station]) -> Self {
        let stations: [Station; PIECES + 1] = std::array::from_fn(|k| stations[k]);
        let mid = (stations[0].pos + stations[PIECES].pos) * 0.5;
        Self {
            bounds: Bounds {
                mid,
                radius: stations.iter().map(|s| (s.pos - mid).length()).fold(0.0, f32::max),
                size: stations.iter().map(|s| s.size).fold(0.0, f32::max),
                order: stations.iter().map(|s| s.order).fold(0.0, f32::max),
            },
            stations,
        }
    }

    /// Reach from a mouth out to a point of the sea.
    fn straight(from: Station, to: Vec3) -> Self {
        let end = Station { pos: to, phase: from.phase - turns((to - from.pos).length(), from.flow.max(0.0015)), bed_m: from.bed_m.min(0.5), ..from };
        Self::curve(from, (from.pos + to) * 0.5, end)
    }

    /// Water of a river from its mouth out to a point of the sea, or closer if it is small.
    fn plume(from: Station, to: Vec3, cell_rad: f32) -> Self {
        let far = (2.0 * HALF_WIDTH * from.flow * (1.0 + FLARE * from.flare) * PLUME_WIDTHS).clamp(PLUME.0 * cell_rad, PLUME.1 * cell_rad.max(BROAD_RAD));
        let way = to - from.pos;
        let to = from.pos + way * (far / way.length().max(1e-9)).min(1.0);
        let mut out = Self::straight(Station { salt: 0.5, ..from }, to);
        for (k, s) in out.stations.iter_mut().enumerate() {
            s.salt = 0.5 + 0.5 * k as f32 / PIECES as f32;
        }
        out
    }

    /// Makes this reach the last one before the mouth.
    fn mix_with_the_sea(&mut self) {
        for (k, s) in self.stations.iter_mut().enumerate() {
            s.salt = 0.5 * smoothstep(0.0, 1.0, k as f32 / PIECES as f32);
            s.sinuous *= 1.0 - 0.8 * k as f32 / PIECES as f32;
        }
    }

    /// River & direction of the flow near `t`, where its meanders cross the axis of the valley.
    fn crossing(&self, t: f32) -> (Station, Vec3) {
        self.crossing_from(t, 0.0)
    }

    /// The same where a river from the left (`side` = 1) or from the right (-1) meets it without crossing any of
    /// its bends: upstream it swings to the other side, then it comes to meet the newcomer.
    fn crossing_from(&self, t: f32, side: f32) -> (Station, Vec3) {
        let (k, frac) = self.bend_near(t, side);
        let (pos, along) = self.at_bend((k, frac));
        (Station { pos, ..Station::mix(&self.stations[k], &self.stations[k + 1], frac) }, along)
    }

    /// Place & direction of the flow where `bend_near` says.
    fn at_bend(&self, (k, frac): (usize, f32)) -> (Vec3, Vec3) {
        let (a, b) = (self.stations[k].pos, self.stations[k + 1].pos);
        ((a + (b - a) * frac).normalize(), (b - a).normalize())
    }

    /// The piece of the reach that `crossing_from` finds, & where along it.
    fn bend_near(&self, t: f32, side: f32) -> (usize, f32) {
        use std::f32::consts::PI;
        let (from, to) = (self.stations[0].phase, self.stations[PIECES].phase);
        // Phases go down with the water: odd multiples of PI bring it from the right to the left.
        let (every, first) = if side == 0.0 { (PI, 0.0) } else { (2.0 * PI, if side > 0.0 { PI } else { 0.0 }) };
        // Phases need not grow evenly along the reach.
        let k = ((t * PIECES as f32) as usize).min(PIECES - 1);
        let near = lerp(self.stations[k].phase, self.stations[k + 1].phase, t * PIECES as f32 - k as f32);
        let nearest = ((near - first) / every).round() * every + first;
        let within = |turn: f32| turn >= to && turn <= from;
        // The newcomer comes between two bends: rather where no oxbow lake lies on its way.
        let clear = |turn: f32| side == 0.0 || [0.0, 1.2, 2.4].iter().all(|ahead| !has_oxbow(turn + OXBOW_TURN + ahead));
        let around = || [0.0f32, 1.0, -1.0, 2.0, -2.0].into_iter().map(|n| nearest + n * every).filter(|&turn| within(turn));
        let turn = around().find(|&turn| clear(turn)).or_else(|| around().next()).unwrap_or(nearest);
        match self.stations.windows(2).position(|w| turn <= w[0].phase && turn >= w[1].phase && w[0].phase > w[1].phase) {
            Some(k) => (k, (self.stations[k].phase - turn) / (self.stations[k].phase - self.stations[k + 1].phase)),
            None => (k, t * PIECES as f32 - k as f32),
        }
    }

    /// Where brooks may end near `t`: the bends of a wide river leave another place to those of each side.
    fn banks(&self, t: f32, mut add: impl FnMut(Bank)) {
        let sides: &[f32] = if self.stations[PIECES].flow > SIZE_WINDING { &[-1.0, 1.0] } else { &[0.0] };
        for &side in sides {
            let (at, downstream) = self.crossing_from(t, side);
            add(Bank { pos: at.pos, downstream, bed_m: at.bed_m.max(1.0), side, size: at.flow });
        }
    }

    /// Makes the bed pass at `bed_m` halfway.
    fn through(mut self, bed_m: f32) -> Self {
        let (from, to) = (self.stations[0].bed_m, self.stations[PIECES].bed_m);
        let bed_m = bed_m.clamp(to.min(from), from);
        for (k, s) in self.stations.iter_mut().enumerate() {
            let t = 2.0 * k as f32 / PIECES as f32;
            s.bed_m = if t <= 1.0 { lerp(from, bed_m, t) } else { lerp(bed_m, to, t - 1.0) };
        }
        self
    }


    /// Its stations between both ends, with `cell`, but for those that lie as low as its end already.
    fn above_its_end(&self, cell: usize) -> [Option<(Vec3, usize)>; PIECES - 1] {
        let end_m = self.stations[PIECES].bed_m;
        std::array::from_fn(|k| { let s = &self.stations[k + 1]; (s.bed_m > end_m).then_some((s.pos, cell)) })
    }

    /// The bed comes down with the ground, whose altitude there is `ground_m`, as soon as it can: the country around would
    /// see it pass on a dyke. Both ends stay where they are.
    fn settle(&mut self, ground_m: &[f32]) {
        let end_m = self.stations[PIECES].bed_m;
        for k in 1..PIECES {
            let (above_m, s) = (self.stations[k - 1].bed_m, &mut self.stations[k]);
            s.bed_m = s.bed_m.min(ground_m[k - 1]).min(above_m).max(end_m);
        }
    }

    /// Distance from `p` to the curve, side of the curve it lies on (1 or -1), and the river there.
    fn closest(&self, p: &Spot) -> (f32, f32, Station) {
        let line: Segments<8> = Segments::new(&self.stations.map(|s| s.pos), 1e-20);
        let (away, at, frac, side) = line.closest(&p.fine);
        (away.sqrt(), side, Station::mix(&self.stations[at], &self.stations[at + 1], frac))
    }
}

impl Bounds {
    /// False only if `p` is further than `distance` from the curve.
    #[inline]
    fn may_reach(&self, p: Vec3, distance: f32) -> bool {
        let limit = (self.radius + distance) * 1.001 + 1e-6;
        (p - self.mid).length_sq() <= limit * limit
    }
}

impl Station {
    #[inline]
    fn mix(a: &Self, b: &Self, t: f32) -> Self {
        Self {
            pos: a.pos + (b.pos - a.pos) * t,
            size: lerp(a.size, b.size, t),
            bed_m: lerp(a.bed_m, b.bed_m, t),
            inland: lerp(a.inland, b.inland, t),
            glacial: lerp(a.glacial, b.glacial, t),
            plain: lerp(a.plain, b.plain, t),
            order: a.order.max(b.order),
            phase: lerp(a.phase, b.phase, t),
            sinuous: lerp(a.sinuous, b.sinuous, t),
            braided: lerp(a.braided, b.braided, t),
            flare: lerp(a.flare, b.flare, t),
            wet: lerp(a.wet, b.wet, t),
            flow: lerp(a.flow, b.flow, t),
            pool: lerp(a.pool, b.pool, t),
            salt: lerp(a.salt, b.salt, t),
            loose: lerp(a.loose, b.loose, t),
            lift_m: lerp(a.lift_m, b.lift_m, t),
        }
    }
}

/// Deterministic pseudo-random number in `[0, 1)`.
fn hash01(x: u32) -> f32 {
    let mut v = x.wrapping_mul(0x85EB_CA6B) ^ 0x27D4_EB2F;
    v = (v ^ (v >> 15)).wrapping_mul(0xC2B2_AE35);
    v = (v ^ (v >> 13)).wrapping_mul(0x27D4_EB2F);
    ((v ^ (v >> 16)) >> 8) as f32 / (1u32 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Rivers seen from afar (~100 m3/s).
    const SIZE_RIVER: f32 = 0.011;
    use crate::{WorldPipeline, WorldSnapshot};
    use world_core::{Stroke, Tool, WorldParams};

    fn world() -> WorldSnapshot {
        let mut p = WorldParams::default();
        p.mesh.subdivision = 6;
        WorldPipeline::new().generate(p)
    }

    /// Rivers that a stroke does not reach come from the former network: this must never show.
    #[test]
    fn rivers_follow_a_stroke_as_if_made_anew() {
        let mut params = WorldParams::default();
        params.mesh.subdivision = 6;
        let mut pipe = WorldPipeline::new();
        let bare = pipe.generate(params.clone());
        let h = &bare.elevation.elevation_m;
        let delta = (0..h.len()).find(|&i| bare.rivers.has_delta(i)).unwrap();
        let river = (0..h.len()).filter(|&i| h[i] > 200.0).max_by(|&a, &b| bare.rivers.discharge[a].total_cmp(&bare.rivers.discharge[b])).unwrap();
        let stroke = |tool, cell: usize, radius_km, amount| {
            let (lat, lon) = bare.mesh.positions[cell].to_lat_lon();
            Stroke { tool, radius_km, hardness: 0.5, amount, biome: None, path: vec![[f64::from(lat).to_degrees(), f64::from(lon).to_degrees()]] }
        };
        let raise = stroke(Tool::Raise, river, 200.0, 1500.0);
        // Painted one after the other, then the last two undone
        let steps = [vec![raise.clone()], vec![raise.clone(), stroke(Tool::Raise, delta, 150.0, -300.0)], vec![raise.clone(), stroke(Tool::Raise, delta, 150.0, -300.0), stroke(Tool::Rough, delta, 250.0, 0.8)], vec![raise]];
        for (k, edits) in steps.into_iter().enumerate() {
            params.edits = edits;
            let (next, anew) = (pipe.generate(params.clone()).rivers, WorldPipeline::new().generate(params.clone()).rivers);
            assert!(next.receiver == anew.receiver && next.offsets == anew.offsets && next.pools == anew.pools && next.delta_of == anew.delta_of, "step {k}");
            let apart = next.reaches.iter().zip(&anew.reaches).filter(|(a, b)| format!("{a:?}") != format!("{b:?}")).count();
            assert_eq!(apart, 0, "of {} reaches, step {k}", next.reaches.len());
            assert_eq!(format!("{:?}", next.deltas), format!("{:?}", anew.deltas), "step {k}");
        }
    }

    #[test]
    fn rivers_flow_down_and_join_up_to_the_sea() {
        let w = world();
        let net = &w.rivers;
        assert!(net.reaches.len() > 100, "Expected many rivers, got {}", net.reaches.len());
        for reach in &net.reaches {
            for pair in reach.stations.windows(2) {
                // The floor of a fjord rises to the sill at its mouth, under the sea.
                assert!(pair[1].bed_m <= pair[0].bed_m.max(0.0) + 0.01, "River flows uphill: {pair:?}");
            }
        }
        // Every displayed river leaves its cell exactly where the next reach begins.
        for i in 0..w.mesh.cell_count() {
            let of = |c: usize| &net.reaches[net.offsets[c] as usize..net.offsets[c + 1] as usize];
            if w.elevation.elevation_m[i] <= 0.0 || net.receiver[i] as usize == i {
                continue;
            }
            // Lakes may evaporate the water of their rivers; elsewhere rivers only grow.
            for reach in of(i).iter().filter(|_| w.lakes.lake_at(i).is_none()) {
                let (a, b) = (reach.stations[0].size, reach.stations[PIECES].size);
                assert!(b >= a - 1e-6, "River loses water in cell {i}: {a} -> {b}");
            }
            if net.discharge[i].sqrt() <= SIZE_DRY {
                assert!(of(i).is_empty() || w.lakes.lake_at(i).is_some(), "River vanishes in cell {i}");
                continue;
            }
            for reach in net.own(i).iter().filter(|r| r.stations[0].inland > 0.0) {
                let end = reach.stations[PIECES].pos;
                // Into the next cell, or into the main river of this one, or into a bay.
                let next = near_cells(&w.mesh, net.receiver[i] as usize, 2).into_iter().flat_map(of).any(|next| (next.stations[0].pos - end).length() < 1e-5)
                    || net.coast.ground_m(&w.mesh, drawn_at(net.cell_rad, &net.coast.meander, end, COURSE_NYQUIST), i) <= 0.0;
                let joined = next
                    || of(i).iter().any(|main| !std::ptr::eq(main, reach) && main.closest(&Spot::new([end.x, end.y, end.z].map(f64::from), Vec3::ZERO)).0 < 1e-5);
                assert!(joined, "River of cell {i} stops before the sea");
            }
        }
    }

    #[test]
    fn strahler_orders_follow_confluences_and_flow_comes_from_rain() {
        let w = world();
        let (net, h) = (&w.rivers, &w.elevation.elevation_m);
        let mut donors = vec![Vec::new(); h.len()];
        for i in 0..h.len() {
            let r = net.receiver[i] as usize;
            if net.strahler[i] > 0 && r != i {
                donors[r].push(net.strahler[i]);
            }
        }
        for i in (0..h.len()).filter(|&i| net.strahler[i] > 0) {
            let top = donors[i].iter().copied().max().unwrap_or(0);
            let twins = donors[i].iter().filter(|&&o| o == top).count();
            let expected = if top == 0 { 1 } else if twins > 1 { top + 1 } else { top };
            assert_eq!(net.strahler[i], expected, "Cell {i}");
        }
        assert!(net.strahler.iter().max() >= Some(&3));

        // Rivers bring the sea no more than the rain that falls on land, and a sizeable share of it.
        let to_sea: f32 = (0..h.len())
            .filter(|&i| h[i] > 0.0 && h[net.receiver[i] as usize] <= 0.0)
            .map(|i| net.discharge[i])
            .sum();
        let rain: f32 = (0..h.len())
            .filter(|&i| h[i] > 0.0)
            .map(|i| w.mesh.areas[i] * world_core::state::precipitation_mm(w.annual_climate.moisture[i]) / 1000.0)
            .sum();
        assert!(to_sea > 0.1 * rain && to_sea < 0.7 * rain, "{to_sea} of {rain}");
    }

    /// Deserts have no river of their own; those that cross them come from wetter lands.
    #[test]
    fn rivers_need_rain() {
        let w = world();
        let (net, h, c) = (&w.rivers, &w.elevation.elevation_m, &w.annual_climate);
        let aridity = |i: usize| precipitation_mm(c.moisture[i]) / evaporation_capacity_mm(c.temperature_c[i]);
        let (mut deserts, mut wet, mut foreign) = (0, 0, 0);
        let mut fed = vec![false; h.len()];
        for &i in net.order_down().iter() {
            fed[i] |= aridity(i) > PERENNIAL.0;
            let r = net.receiver[i] as usize;
            fed[r] |= fed[i];
            if aridity(i) < 0.2 {
                deserts += 1;
                let flows = net.discharge_m3s(i, 6371.0) > 1.0;
                wet += flows as usize;
                foreign += (flows && fed[i]) as usize;
                assert_eq!(net.wetness(i), 0.0, "Brooks in the desert of cell {i}");
            }
        }
        assert!(deserts > 100, "Too few deserts: {deserts}");
        assert_eq!(wet, foreign, "Rivers born in deserts");
        assert!(wet * 20 < deserts, "{wet} of {deserts} desert cells have a river");
    }

    /// Without water, rivers leave no trace on plains.
    #[test]
    fn dry_plains_have_no_furrows() {
        let w = WorldPipeline::new().generate(WorldParams::default());
        let (net, straight) = (&w.rivers, Noise3D::new(1));
        let mut checked = 0;
        for i in (0..w.mesh.cell_count()).filter(|&i| net.ground_m[i] > 0.0) {
            let dry = |i: usize| net.plains[i] == 1.0 && net.yields[i] == 0.0 && net.traces_nothing(i);
            if !dry(i) || !w.mesh.neighbors_of(i).iter().all(|&nb| dry(nb as usize)) {
                continue;
            }
            for reach in &net.reaches[net.offsets[i] as usize..net.offsets[i + 1] as usize] {
                let p = reach.stations[3].pos;
                let s = net.sample(&w.mesh, &straight, p, w.mesh.nearest_cell(p), 5e-5, 0.0);
                checked += 1;
                assert!(s.valley < 0.01 && s.channel < 0.01, "Dry bed in cell {i}");
                assert!(s.walls.grip < 0.01, "Dry valley in cell {i}: {:?}", s.walls);
            }
        }
        assert!(checked > 30, "Only {checked} dry valleys");
    }

    /// From afar, thin rivers keep the altitude of their bed.
    /// So would a river on its last way to the sea, above low shores.
    #[test]
    fn rivers_come_down_to_low_shores() {
        let w = world();
        let (net, mesh) = (&w.rivers, &w.mesh);
        let (mut points, mut perched) = (0, 0);
        for cell in (0..mesh.cell_count()).filter(|&i| net.ground_m[i] > 0.0) {
            // Those come after the reaches of the cell itself.
            let first = net.offsets[cell] as usize + net.own[cell] as usize;
            for s in net.reaches[first..net.offsets[cell + 1] as usize].iter().flat_map(|r| r.stations).filter(|s| s.inland > 0.0) {
                points += 1;
                perched += (s.bed_m > 30.0 + net.coast.ground_m(mesh, drawn_at(net.cell_rad, &net.coast.meander, s.pos, COURSE_NYQUIST), cell).max(1.0)) as u32;
            }
        }
        assert!(points > 10_000, "Only {points} points");
        assert!((perched as f32) < 0.003 * points as f32, "{perched} points out of {points} lie high above the ground");
    }

    /// Nor does a river flow below the one it joins.
    #[test]
    fn rivers_meet_at_the_same_level() {
        let w = world();
        let (net, mesh) = (&w.rivers, &w.mesh);
        let (mut meetings, mut sunk) = (0, 0);
        for cell in (0..mesh.cell_count()).filter(|&i| net.ground_m[i] > 0.0) {
            // The river that goes through comes last, after those that join it.
            let Some((stem, others)) = net.own(cell).split_last() else { continue };
            for end in others.iter().map(|r| r.stations[PIECES]) {
                let at = Spot::new([end.pos.x, end.pos.y, end.pos.z].map(f64::from), Vec3::ZERO);
                let (away, _, trunk) = stem.closest(&at);
                if away < 0.01 * net.cell_rad {
                    meetings += 1;
                    sunk += (trunk.bed_m > end.bed_m + 5.0) as u32;
                }
            }
        }
        println!("{sunk} of {meetings} confluences: the river that joins flows lower");
        assert!(meetings > 1000, "Only {meetings} confluences");
        assert!((sunk as f32) < 0.003 * meetings as f32, "{sunk} rivers out of {meetings} flow below the one they join");
    }

    /// A brook above the country around would hold it up as a tableland, that ends in a cliff where its reach does.
    #[test]
    fn brooks_run_on_the_drawn_ground() {
        let w = world();
        let (net, mesh) = (&w.rivers, &w.mesh);
        let land: Vec<usize> = (0..mesh.cell_count()).filter(|&i| net.ground_m[i] > 0.0).step_by(12).collect();
        let count = |&cell: &usize| {
            let above_m = |p: &crate::streams::Point| p.bed_m - net.coast.ground_m(mesh, drawn_at(net.cell_rad, &net.coast.meander, p.pos, BROOK_NYQUIST), cell).max(1.0);
            let all: Vec<f32> = net.tree(mesh, cell).streams.iter().flat_map(|s| s.points.map(|p| above_m(&p))).collect();
            (all.len(), all.iter().filter(|&&m| m > 60.0).count())
        };
        let (points, perched) = land.par_iter().map(count).reduce(|| (0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        assert!(points > 10_000, "Only {points} points");
        assert!((perched as f32) < 0.01 * points as f32, "{perched} points out of {points} lie high above the ground");
    }

    #[test]
    fn beds_do_not_depend_on_the_zoom() {
        let w = world();
        let straight = Noise3D::new(1);
        for reach in w.rivers.reaches.iter().filter(|r| r.stations[3].wet > 0.5 && r.stations[3].bed_m > 60.0).step_by(40) {
            let p = reach.stations[3].pos;
            for pixel in [1e-5f32, 1e-4, 3.8e-4, 8e-4] {
                let s = w.rivers.sample(&w.mesh, &straight, p, w.mesh.nearest_cell(p), pixel, 0.0);
                assert!(s.channel < 0.02 || s.bed_m > 20.0, "Bed at {} m seen with pixels of {pixel}", s.bed_m);
            }
        }
    }

    /// Mountains hold back water: lakes behind moraines in glacial valleys & in high basins.
    #[test]
    fn mountains_have_lakes() {
        let w = WorldPipeline::new().generate(WorldParams::default());
        assert!(w.rivers.pools > 80, "Only {} valley lakes", w.rivers.pools);
        let high = w.lakes.lakes.iter().filter(|l| l.level_m > 800.0).count();
        assert!(high >= 10, "Only {high} highland lakes");
    }

    /// Brooks flow into another river at an angle, instead of following it side by side for miles.
    #[test]
    fn brooks_do_not_run_beside_the_river_they_join() {
        let w = world();
        let (mesh, net) = (&w.mesh, &w.rivers);
        let before = 0.02 * net.cell_rad;
        let (mut mouths, mut beside) = (0, 0);
        let (mut middles, mut close, mut nowhere) = (0, 0, 0);
        for cell in (0..mesh.positions.len()).filter(|&i| net.ground_m[i] > 0.0).step_by(23) {
            let tree = net.tree(mesh, cell);
            let lines: Vec<_> = tree.streams.iter().map(|s| Segments::<4>::new(&s.points.map(|p| p.pos), 1e-24)).collect();
            for (k, stream) in tree.streams.iter().enumerate() {
                // Halfway, other rivers are left alone.
                let p = (stream.points[1].pos + stream.points[2].pos) * 0.5;
                let ends = [stream.points[0].pos, stream.points[stream.points.len() - 1].pos];
                if ends.iter().all(|&e| (p - e).length() > 1.5 * before) {
                    let at = [p.x, p.y, p.z].map(f64::from);
                    let mut nearest = f32::MAX;
                    for (o, line) in lines.iter().enumerate() {
                        // Those that flow into this one are meant to be there.
                        let mouth = tree.streams[o].points[stream.points.len() - 1].pos;
                        if o != k && lines[k].closest(&[mouth.x, mouth.y, mouth.z].map(f64::from)).0.sqrt() > 1e-2 * before {
                            nearest = nearest.min(line.closest(&at).0.sqrt());
                        }
                    }
                    net.for_each_near(mesh, cell, |r| {
                        for pair in r.stations.windows(2) {
                            let way = pair[1].pos - pair[0].pos;
                            let t = ((p - pair[0].pos).dot(way) / way.length_sq().max(1e-24)).clamp(0.0, 1.0);
                            nearest = nearest.min((p - pair[0].pos - way * t).length());
                        }
                    });
                    middles += 1;
                    close += (nearest < 0.4 * before) as usize;
                }
                let end = ends[1];
                let goes_on = tree.streams.iter().any(|o| (o.points[0].pos - end).length() < 1e-3 * before);
                let start = stream.points[0].pos;
                if goes_on || (end - start).length() < 2.0 * before {
                    continue;
                }
                // The place reached a little before the mouth
                let (a, b) = (stream.points[stream.points.len() - 2].pos, end);
                let p = if (b - a).length() > before { b + (a - b).normalize() * before } else { a };
                let far = (p - end).length();
                let at = [p.x, p.y, p.z].map(f64::from);
                let mut nearest = f32::MAX;
                for (o, line) in lines.iter().enumerate() {
                    if o != k {
                        nearest = nearest.min(line.closest(&at).0.sqrt());
                    }
                }
                net.for_each_near(mesh, cell, |r| {
                    for pair in r.stations.windows(2) {
                        let way = pair[1].pos - pair[0].pos;
                        let t = ((p - pair[0].pos).dot(way) / way.length_sq().max(1e-24)).clamp(0.0, 1.0);
                        nearest = nearest.min((p - pair[0].pos - way * t).length());
                    }
                });
                let tip = [end.x, end.y, end.z].map(f64::from);
                let mut gap = lines.iter().enumerate().filter(|&(o, _)| o != k).map(|(_, l)| l.closest(&tip).0.sqrt()).fold(f32::MAX, f32::min);
                net.for_each_near(mesh, cell, |r| {
                    for pair in r.stations.windows(2) {
                        let way = pair[1].pos - pair[0].pos;
                        let t = ((end - pair[0].pos).dot(way) / way.length_sq().max(1e-24)).clamp(0.0, 1.0);
                        gap = gap.min((end - pair[0].pos - way * t).length());
                    }
                });
                nowhere += (gap > 0.02 * before) as usize;
                mouths += 1;
                beside += (nearest < 0.5 * far) as usize;
            }
        }
        println!("{beside} of {mouths} brooks run beside the river they join (less than 30 degrees); {close} of {middles} pass within ~500 m of another");
        assert!(mouths > 1000, "Only {mouths} mouths");
        assert!(nowhere == 0, "{nowhere} of {mouths} brooks end nowhere");
        assert!(beside * 12 <= mouths, "{beside} of {mouths} brooks run beside the river they join");
        assert!(close * 50 <= middles, "{close} of {middles} brooks pass close to another one");
    }

    /// Rivers start from nothing, never shrink where it rains, and never stop on their way.
    #[test]
    fn rivers_start_as_trickles_and_go_on() {
        let w = world();
        let net = &w.rivers;
        let of = |c: usize| &net.reaches[net.offsets[c] as usize..net.offsets[c + 1] as usize];
        let mut sources = 0;
        for i in (0..w.mesh.cell_count()).filter(|&i| net.ground_m[i] > 0.0 && net.receiver[i] as usize != i) {
            let r = net.receiver[i] as usize;
            for reach in net.own(i).iter().filter(|x| x.stations[0].inland > 0.0) {
                let (first, last) = (&reach.stations[0], &reach.stations[PIECES]);
                if first.size == 0.0 {
                    sources += 1;
                    assert_eq!(first.flow, 0.0, "River born large in cell {i}");
                }
                // What leaves a cell enters the next one, or its main river.
                let next = near_cells(&w.mesh, r, 2).into_iter().flat_map(of).filter(|x| !std::ptr::eq(*x, reach));
                let in_a_bay = net.coast.ground_m(&w.mesh, drawn_at(net.cell_rad, &net.coast.meander, last.pos, COURSE_NYQUIST), i) <= 0.0;
                let end = Spot::new([last.pos.x, last.pos.y, last.pos.z].map(f64::from), Vec3::ZERO);
                let carried = next.filter(|x| x.closest(&end).0 < 1e-5).map(|x| x.closest(&end).2.flow).fold(0.0, f32::max);
                // Smaller ones are never drawn, and dry lands drink the others.
                let dry = |i: usize| net.yields[i] < 0.2;
                assert!(net.ground_m[r] <= 0.0 || in_a_bay || last.flow < 0.0015 || dry(i) || dry(r) || carried > 0.9 * last.flow - 1e-4, "River of {} stops in cell {i}: {carried}", last.flow);
            }
        }
        assert!(sources > 100, "Only {sources} sources");
    }

    #[test]
    fn deltas_and_fjords_are_drawn_at_the_shore() {
        let w = world();
        let straight = Noise3D::new(1);
        let at = |p: Vec3| w.rivers.sample(&w.mesh, &straight, p, w.mesh.nearest_cell(p), 1e-5, 0.0);
        assert!(!w.rivers.deltas.is_empty(), "Expected deltas");
        for delta in &w.rivers.deltas {
            let (shore, front) = delta.edges(0.0);
            assert!(front > shore && delta.arms.contains(&0.0), "Delta without land");
            assert!(at(delta.at(lerp(shore, front, 0.2), 0.0)).built > 0.9, "Missing delta land");
            assert!(at(delta.at(1.3 * front, 0.0)).built == 0.0, "Endless delta");
        }
        let mut flooded = 0;
        for i in (0..w.mesh.cell_count()).filter(|&i| w.rivers.fjord[i]) {
            for reach in w.rivers.own(i) {
                let s = at(reach.stations[PIECES].pos);
                assert!(s.bed_m < 0.0 && s.glacial > 0.1, "Dry fjord: {s:?}");
                flooded += 1;
            }
        }
        assert!(flooded > 20, "Too few fjords: {flooded}");
    }

    /// Lower than the river where they leave it, the arms of a delta would dig a hole in its bed.
    #[test]
    fn arms_of_deltas_part_at_the_level_of_their_river() {
        let w = world();
        let (mut arms, mut high) = (0, 0);
        let all = &w.rivers.reaches;
        for from in all.iter().map(|r| r.stations[0]).filter(|s| s.inland == 0.0 && s.bed_m > 0.0) {
            let spot = Spot::new([from.pos.x, from.pos.y, from.pos.z].map(f64::from), Vec3::ZERO);
            for river in all.iter().filter(|r| r.stations[0].inland > 0.0 && r.bounds.may_reach(from.pos, 0.0)) {
                let (away, _, s) = river.closest(&spot);
                if away < 1.0e-6 {
                    arms += 1;
                    high += (s.bed_m > 5.0) as u32;
                    assert!((s.bed_m - from.bed_m).abs() < 1.0, "An arm starts at {} m, its river is at {} m", from.bed_m, s.bed_m);
                }
            }
        }
        assert!(arms > 50 && high > 10, "Only {arms} arms, {high} of them above 5 m");
    }

    /// Rivers end where they first meet the sea of the maps: none comes out of it again, and what they
    /// build stands against the coast, clear of the other mouths.
    #[test]
    fn rivers_never_come_back_from_the_sea() {
        let w = WorldPipeline::new().generate(WorldParams::default());
        let net = &w.rivers;
        let map = |p: Vec3| drawn_at(net.cell_rad, &net.coast.meander, p, COURSE_NYQUIST);
        let ground = |p: Vec3, near: usize| net.coast.ground_m(&w.mesh, p, near);
        let (mut mouths, mut back, mut short) = (0, 0, 0);
        for (&cell, course) in &net.last_courses {
            let cell = cell as usize;
            if course.len() < 2 || net.discharge_m3s(cell, 6371.0) < 5.0 {
                continue;
            }
            mouths += 1;
            // The course is land up to its end but for pools that rivers fill, and then the sea begins.
            let shore = Shore::around(&net.coast, &w.mesh, cell);
            let line: Vec<Vec3> = course.windows(2).flat_map(|p| (0..4).map(move |k| p[0] + (p[1] - p[0]) * (k as f32 / 4.0))).map(|p| map(p.normalize())).collect();
            back += (line.iter().take(line.len() - 2).filter(|&&p| shore.is_sea(p)).count() > 1) as usize;
            let end = map(course[course.len() - 1]);
            let (east, north) = end.tangent_basis();
            let near_sea = (0..16).any(|k| {
                let a = k as f32 * std::f32::consts::TAU / 16.0;
                shore.is_sea((end + (east * a.cos() + north * a.sin()) * (0.03 * net.cell_rad)).normalize())
            });
            short += !near_sea as usize;
        }
        println!("{mouths} mouths: {back} cross the sea, {short} end before it; {} deltas", net.deltas.len());
        assert!(mouths > 1000 && net.deltas.len() > 40);
        assert!(back * 100 <= mouths && short * 100 <= mouths, "Of {mouths} rivers {back} cross the sea & {short} end before it");
        for delta in &net.deltas {
            let near = w.mesh.nearest_cell(delta.apex);
            for k in -12..=12 {
                let angle = 0.1 * k as f32;
                let (from, to) = delta.edges(angle);
                if to - from > 0.03 * net.cell_rad {
                    // Land on the inner side, open water ahead.
                    let ahead = delta.at(to + 0.4 * (to - from), angle);
                    assert!(ground(delta.at(0.93 * from, angle), near) > -30.0, "Delta off the coast");
                    assert!(ground(ahead, near) < 30.0, "Delta that dams a strait");
                }
            }
        }
    }

    #[test]
    fn water_is_drawn_on_the_simulated_course() {
        let w = world();
        let straight = Noise3D::new(1);
        // Nyquist 0 disables meanders, leaving the exact simulated course.
        let at = |p: Vec3| w.rivers.sample(&w.mesh, &straight, p, w.mesh.nearest_cell(p), 1e-5, 0.0);
        // Both ends: a river may dry up inside a lake.
        // Frozen rivers are hidden under the snow of plains.
        let mild = |p: Vec3| {
            let i = w.mesh.nearest_cell(p);
            w.rivers.thawed[i] == 1.0 && w.mesh.neighbors_of(i).iter().all(|&nb| w.rivers.thawed[nb as usize] == 1.0)
        };
        // Past its mouth a river only tints the sea.
        let big = |r: &&Reach| mild(r.stations[3].pos) && r.stations[0].salt < 0.5 && r.stations.iter().all(|s| s.size.min(s.flow) > SIZE_RIVER && s.wet == 1.0);
        let mut checked = 0;
        for reach in w.rivers.reaches.iter().filter(big) {
            let s = at(reach.stations[PIECES / 2].pos);
            assert!(s.water > 0.99 && s.valley > 0.5, "Missing water: {s:?}");
            checked += 1;
        }
        assert!(checked > 20, "Too few rivers to check: {checked}");
        // With meanders, crossing any large river must still meet its water: look for it across the
        // valley, at the scale of a pixel of ~200 m.
        let meander = &w.rivers.coast.meander;
        let px = 3e-5;
        // Arms of deltas may be shorter than a meander: their land is checked in another test.
        let is_arm = &|r: &Reach| r.stations[0].inland == 0.0 && r.stations[0].bed_m > 0.0;
        let courses = (0..w.mesh.cell_count()).flat_map(|i| {
            let range = w.rivers.offsets[i] as usize..w.rivers.offsets[i + 1] as usize;
            w.rivers.reaches[range].iter().filter(move |r| !is_arm(r))
        });
        for reach in courses.filter(big) {
            let (a, b) = (reach.stations[2].pos, reach.stations[4].pos);
            let across = a.cross(b - a).normalize();
            let reach_out = 0.2 * w.rivers.cell_rad;
            let steps = (4.0 * reach_out / px) as i32;
            // From where the map draws this point: close to the sea, the line would pass in front of the mouth.
            let from = w.rivers.drawn_at(meander, reach.stations[3].pos, 0.85 / px);
            let wet = (-steps..=steps).any(|k| {
                let p = (from + across * (k as f32 * 0.25 * px)).normalize();
                let s = w.rivers.sample(&w.mesh, meander, p, w.mesh.nearest_cell(p), px, 0.85 / px);
                s.water > 0.75
            });
            assert!(wet, "Meanders interrupt a river near {:?}", reach.stations[3]);
        }
        // Open sea far from any shore has no river.
        let sea = (0..w.mesh.cell_count())
            .min_by(|&a, &b| w.elevation.elevation_m[a].total_cmp(&w.elevation.elevation_m[b]))
            .unwrap();
        assert_eq!(at(w.mesh.positions[sea]).water, 0.0);
    }

    /// The winding line that water follows along a course, as `Channel::at` draws it close up, and its width.
    #[test]
    fn rivers_meet_where_it_costs_least() {
        let mut met = 0;
        for (n, cell_rad) in (0..3000u32).zip([0.00157, 0.04].into_iter().cycle()) {
            let at = |x: f32, y: f32| Vec3::new(1.0, x * cell_rad, y * cell_rad).normalize();
            let chance = |k: u32| hash01(n * 64 + k);
            let wind = |k: u32| 0.6 * (chance(k) - 0.5);
            let station = |pos: Vec3, phase: f32| Station {
                pos, phase, size: 0.01, bed_m: 1.0, inland: 1.0, glacial: 0.0, plain: 0.0, order: 1.0, sinuous: 0.0, braided: 0.0, flare: 0.0,
                wet: 1.0, flow: 0.01, pool: 0.0, salt: 0.0, loose: 1.0, lift_m: 0.0,
            };
            let first = 800.0 * chance(0);
            let (from, to) = (station(at(-0.5, wind(1)), first), station(at(0.5, wind(2)), first - 300.0 * chance(3).powi(3)));
            let (stem, side, fjord) = (Reach::curve(from, at(wind(4), wind(5)), to), if n / 2 % 2 == 0 { 1.0 } else { -1.0 }, n % 7 == 0);
            let comers: Vec<(Vec3, Vec3)> = (0..n % 4 + 1).map(|k| {
                let start = at(wind(6 + 2 * k), 0.6 * side * (chance(7 + 2 * k) - 0.2));
                (start, (at(0.0, 0.0) - start).normalize())
            }).collect();
            // All costs in full
            let line = stem.stations.map(|s| s.pos);
            let mut costs: Vec<[(f32, usize); PLACES]> = Vec::new();
            for &(from, heading) in &comers {
                let above = costs.last().copied();
                costs.push(std::array::from_fn(|k| {
                    let (at, trunk) = stem.crossing_from(place(k), side);
                    let (way, straight) = (Joining::new(from, heading, at.pos, trunk, side), (from - at.pos).normalize());
                    let bent = |a: Vec3| 1.0 - a.dot(straight);
                    let length: f32 = (0..12).map(|k| (way.at((k + 1) as f32 / 12.0) - way.at(k as f32 / 12.0)).length()).sum();
                    let own = 2.0 * bent(Joining::upstream(at.pos, trunk, side)) + 0.7 * bent(heading * -1.0) + 0.6 * length / cell_rad + 20.0 * way.crosses(&line) as f32
                        + if fjord && place(k) < 0.5 { 100.0 } else { 0.0 };
                    let Some(above) = above else { return (own, 0) };
                    let (best, at) = (0..=k).map(|j| (above[j].0 + 30.0 * (1.0 - (place(k) - place(j)) / 0.14).max(0.0), j)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
                    (own + best, at)
                }));
            }
            let last = costs[costs.len() - 1];
            let mut k = (0..PLACES).min_by(|&a, &b| last[a].0.total_cmp(&last[b].0)).unwrap();
            let mut plain = vec![0.0; comers.len()];
            for (n, cost) in costs.iter().enumerate().rev() {
                plain[n] = place(k);
                k = cost[k].1;
            }
            assert_eq!(confluences(&stem, side, &comers, fjord, cell_rad), plain, "rivers {n}");
            met += plain.windows(2).filter(|w| w[1] > w[0]).count();
        }
        assert!(met > 1000, "Only {met} rivers come in below another one");
    }

    #[test]
    fn lines_cross_as_often_as_their_pieces_do() {
        for n in 0..2000u32 {
            let line = |of: u32, count: u32| -> Vec<Vec3> {
                (0..count).map(|k| Vec3::new(1.0, 1e-3 * hash01(n * 997 + of + 2 * k), 1e-3 * hash01(n * 997 + of + 2 * k + 1)).normalize()).collect()
            };
            let (a, b) = (line(0, n % 13 + 1), line(101, n % 31));
            let (east, north) = a[0].normalize().tangent_basis();
            let flat = |p: Vec3| ((p - a[0]).dot(east), (p - a[0]).dot(north));
            let turn = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
            let cross = |v: &[Vec3], w: &[Vec3]| {
                let (a, b, c, d) = (flat(v[0]), flat(v[1]), flat(w[0]), flat(w[1]));
                turn(a, b, c) * turn(a, b, d) < 0.0 && turn(c, d, a) * turn(c, d, b) < 0.0
            };
            assert_eq!(cuts(&a, &b), a.windows(2).map(|v| b.windows(2).filter(|w| cross(v, w)).count()).sum::<usize>(), "lines {n}");
        }
    }

    #[test]
    fn many_points_are_drawn_where_each_one_would_be() {
        let noise = Noise3D::new(5);
        let points: Vec<Vec3> = (0..30_003).map(|i| {
            let t = i as f32;
            Vec3::new((t * 0.37).sin(), (t * 0.73).cos(), (t * 0.11).sin()).normalize()
        }).collect();
        for cell_rad in [0.00157, 0.0094, 0.04] {
            let mut drawn = points.clone();
            drawn_all(cell_rad, &noise, &mut drawn, COURSE_NYQUIST);
            for (&p, a) in points.iter().zip(drawn) {
                let b = drawn_at(cell_rad, &noise, p, COURSE_NYQUIST);
                assert_eq!([a.x, a.y, a.z].map(f32::to_bits), [b.x, b.y, b.z].map(f32::to_bits), "{p:?}, cells of {cell_rad}");
            }
        }
    }

    fn thread(course: &[Station]) -> Vec<(Vec3, f32)> {
        let mut out = Vec::new();
        for pair in course.windows(2) {
            let way = pair[1].pos - pair[0].pos;
            let (up, left) = (way.normalize() * -1.0, pair[0].pos.cross(way).normalize());
            let steps = (((pair[1].phase - pair[0].phase).abs() / 0.35).ceil() as usize).clamp(1, 4000);
            for k in 0..steps {
                let s = Station::mix(&pair[0], &pair[1], k as f32 / steps as f32);
                let width = 2.0 * HALF_WIDTH * s.flow;
                let vigor = 0.62 + 0.30 * (0.29 * s.phase + 1.0).sin() + 0.20 * (0.113 * s.phase).sin();
                let swing = s.loose * width * (0.35 + MEANDER_SWING * s.sinuous) * vigor * (s.phase + 0.18 * s.phase.sin()).sin();
                let loops = s.loose * 0.48 * width * s.sinuous * vigor * (2.0 * s.phase).sin();
                out.push((s.pos + left * swing - up * loops, width));
            }
        }
        let last = course[course.len() - 1];
        out.push((last.pos, 2.0 * HALF_WIDTH * last.flow));
        out
    }

    /// Whether two threads cross further than `free` from `end`.
    fn threads_cross(a: &[(Vec3, f32)], b: &[(Vec3, f32)], end: Vec3, free: f32) -> bool {
        const BLOCK: usize = 12;
        let blocks = |line: &[(Vec3, f32)]| -> Vec<(Vec3, f32, Vec<Vec3>)> {
            (0..line.len().saturating_sub(1)).step_by(BLOCK).map(|k| {
                let part: Vec<Vec3> = line[k..(k + BLOCK + 1).min(line.len())].iter().map(|p| p.0).collect();
                (part[0], part.iter().map(|&p| (p - part[0]).length()).fold(0.0, f32::max), part)
            }).collect()
        };
        let theirs = blocks(b);
        blocks(a).iter().any(|(m, r, x)| {
            theirs.iter().filter(|(n, q, _)| (*m - *n).length() <= r + q).any(|(_, _, y)| {
                x.windows(2).any(|pair| (pair[0] - end).length() > free && cuts(pair, y) > 0)
            })
        })
    }

    /// Rivers meet once, at their confluence: neither they nor their bends cut through each other.
    #[test]
    fn rivers_meet_without_crossing() {
        let w = WorldPipeline::new().generate(WorldParams::default());
        let (net, mesh) = (&w.rivers, &w.mesh);
        let seen = |r: &Reach| r.stations[0].inland > 0.0 && r.stations[PIECES].flow > 0.004;
        let threads: Vec<Vec<(Vec3, f32)>> = net.reaches.par_iter().map(|r| if seen(r) { thread(&r.stations) } else { Vec::new() }).collect();
        let touches = |r: &Reach, p: Vec3| r.closest(&Spot::new([p.x, p.y, p.z].map(f64::from), Vec3::ZERO)).0 < 1e-5;
        // Rivers that flow into another one & those that cut through one, inland then in the last cells before the sea;
        // brooks, and those that cut through a river.
        let count = |i: usize| {
            let mut n = [0usize; 6];
            let range = |c: usize| net.offsets[c] as usize..net.offsets[c + 1] as usize;
            let near: Vec<usize> = near_cells(mesh, i, 1).into_iter().flat_map(range).filter(|&k| seen(&net.reaches[k])).collect();
            for k in range(i).filter(|&k| seen(&net.reaches[k])) {
                let last = 2 * (k >= net.offsets[i] as usize + net.own[i] as usize) as usize;
                let a = &net.reaches[k];
                let (start, end) = (a.stations[0].pos, a.stations[PIECES].pos);
                let goes_on = |o: usize| (net.reaches[o].stations[0].pos - end).length() < 1e-5;
                let ends_here = !near.iter().any(|&o| goes_on(o));
                let mut met = false;
                let cut = near.iter().filter(|&&o| o != k && !goes_on(o)).filter(|&&o| {
                    let b = &net.reaches[o];
                    let joins = ends_here && touches(b, end);
                    met |= joins;
                    // Each pair counts once, for the one that flows into the other.
                    if touches(a, b.stations[PIECES].pos) || (!joins && o < k) || (b.stations[0].pos - start).length() < 1e-5 {
                        return false;
                    }
                    let width = 2.0 * HALF_WIDTH * b.stations[PIECES].flow.max(a.stations[PIECES].flow);
                    threads_cross(&threads[k], &threads[o], end, if joins { 0.8 * width } else { 0.0 })
                }).count();
                n[last] += met as usize;
                n[last + 1] += (cut > 0) as usize;
            }
            for stream in net.tree(mesh, i).streams.iter().filter(|_| i % 20 == 0) {
                let yields = net.yields[i].sqrt();
                let line = stream.points.map(|p| Station {
                    pos: p.pos, size: p.size, flow: p.size * yields, phase: p.phase, loose: p.loose, sinuous: 0.8 - 0.8 * net.rugged[i], ..net.reaches[0].stations[0]
                });
                let end = line[line.len() - 1];
                if end.flow < 0.0015 {
                    continue;
                }
                let own = thread(&line);
                n[4] += 1;
                n[5] += near.iter().any(|&o| {
                    let there = net.reaches[o].closest(&Spot::new([end.pos.x, end.pos.y, end.pos.z].map(f64::from), Vec3::ZERO));
                    threads_cross(&own, &threads[o], end.pos, if there.0 < 1e-5 { 1.6 * HALF_WIDTH * there.2.flow } else { 0.0 })
                }) as usize;
            }
            n
        };
        let n = (0..mesh.cell_count()).into_par_iter().filter(|&i| net.ground_m[i] > 0.0).map(count).reduce(|| [0; 6], |a, b| std::array::from_fn(|k| a[k] + b[k]));
        println!("{} confluences inland, {} rivers cut through another one; {} & {} near the sea; {} of {} brooks cut through a river", n[0], n[1], n[2], n[3], n[5], n[4]);
        assert!(n[0] > 1000 && n[4] > 5000, "Too few rivers: {n:?}");
        assert!(n[1] * 200 <= n[0], "{} rivers cut through another one, for {} confluences", n[1], n[0]);
        assert!(n[3] * 5 <= n[2], "Near the sea {} rivers cut through another one, for {} confluences", n[3], n[2]);
        assert!(n[5] * 50 <= n[4], "{} of {} brooks cut through a river", n[5], n[4]);
    }
}

/// Copies of some slots of `RiverNetwork::trees`.
pub struct Slots(Vec<OnceLock<Box<Tree>>>);
impl Slots {
    /// Where the first one is, and the size of each.
    pub fn first(&self) -> (usize, usize) {
        (self.0.as_ptr() as usize, std::mem::size_of::<OnceLock<Box<Tree>>>())
    }
}
