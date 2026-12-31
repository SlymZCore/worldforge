//! Erosion of the relief by rivers, glaciers & rockfalls on the geodesic mesh.
//!
//! Rain runs downhill along a drainage network that always reaches the sea (priority-flood),
//! rivers gather it and incise the relief following the stream power law
//! `dh/dt = -K * sqrt(Q) * slope`, and part of the sediment settles in lakes, valleys & deltas.
//!
//! Glaciers of the last ice age follow the same paths: snow feeds them where it survives summer,
//! they melt lower down, scour their bed and leave hollows that become lakes. Slopes too steep to
//! hold crumble onto their neighbors, faster where water freezes & thaws.

use rayon::prelude::*;
use crate::refine::BROAD_RAD;
use world_core::math::smoothstep;
use world_core::noise::Noise3D;
use world_core::rng::Rng64;
use world_core::state::precipitation_mm;
use crate::geology::{wear, GeologyState, Wear};
use world_core::rock::RockTables;
use world_core::{ClimateState, ElevationState, ErosionTraces, SphereMesh, WorldParams, WorldSeed};

/// Number of incision steps; rivers are re-routed between steps.
pub const STEPS: usize = 10;
/// Total incision over all steps at strength 1. Slopes & discharges are expressed in cell units,
/// so the result does not depend on planet radius and only weakly on mesh resolution.
const INCISION: f32 = 1.5;
/// Share of the local sediment load that settles on the way (Davy & Lague deposition number).
const DEPOSITION: f32 = 0.35;
/// Smallest drop (m) imposed along flow paths, so that flats & lakes drain too.
const MIN_DROP_M: f32 = 0.01;
/// Deltas never rise above this depth: erosion leaves coastlines where tectonics put them.
const DELTA_TOP_M: f32 = -30.0;

/// Ice ages are colder than the present climate by this much (deg C).
const ICE_AGE_COOLING_C: f32 = 7.0;
/// Ice melted per year for each degree above `MELT_START_C` (m).
const MELT_M_PER_C: f32 = 0.25;
const MELT_START_C: f32 = -4.0;
/// Glaciers leave their mark below the first of these yearly means (present deg C), none above the
/// second: during ice ages the ice of the Alps stopped where it is now ~10 deg C.
const MILD_C: (f32, f32) = (6.0, 10.5);
/// Glacier scouring over all steps at strength 1, as `INCISION`.
const SCOURING: f32 = 1.3;
/// Depth of the large hollows that glaciers leave (m), and how likely one is where most favorable.
const HOLLOW_M: f32 = 140.0;
const HOLLOW_ODDS: f32 = 0.45;
/// Smallest & largest of them, in cells.
const HOLLOW_SMALLEST: f32 = 0.10;
const HOLLOW_LARGEST: f32 = 14.0;
/// Basins of high mountains: lowest altitude (m), depth (m), number & least distance (radians).
const HIGHLAND_M: f32 = 1000.0;
const HIGHLAND_DEPTH_M: f32 = 130.0;
const HIGHLAND_BASINS: usize = 14;
const HIGHLAND_SPACING: f32 = 0.075;
/// Steepest regional slope that holds (m of drop per radian; ~2.5 % on Earth). A cell spans tens
/// of km, so this stands for flanks whose cliffs are far steeper.
const STABLE_SLOPE: f32 = 160_000.0;

/// How much steeper the ground is between the cells of a mesh than between those of ~60 km: the closer two places,
/// the less their altitudes differ, but not in proportion.
fn steeper(mesh: &SphereMesh) -> f32 {
    (BROAD_RAD / mesh.avg_edge_rad).max(1.0).powf(0.45)
}

/// Drainage network of the land cells (`elevation > 0`).
pub struct Drainage {
    /// Downstream neighbor of each land cell (itself for ocean cells & sinks).
    pub receiver: Vec<u32>,
    /// Land cells, every cell coming after its receiver.
    pub order: Vec<u32>,
    /// Elevation with closed depressions filled up to their spill level.
    pub filled: Vec<f32>,
}

/// Queue that gives the lowest altitude first, then the lowest cell, when none that enters lies below the last one out:
/// a radix heap, several times faster than a binary one on millions of cells.
struct Rising {
    last: u64,
    /// By the highest bit that tells a key from `last`
    buckets: [Vec<u64>; 65],
}

impl Rising {
    fn new() -> Self {
        Self { last: 0, buckets: std::array::from_fn(|_| Vec::new()) }
    }

    /// Non-negative floats sort like their bit patterns, which gives a total deterministic order.
    #[inline]
    fn push(&mut self, altitude: f32, cell: u32) {
        self.file(u64::from(altitude.to_bits()) << 32 | u64::from(cell));
    }

    #[inline]
    fn file(&mut self, key: u64) {
        debug_assert!(key >= self.last);
        self.buckets[64 - (key ^ self.last).leading_zeros() as usize].push(key);
    }

    fn pop(&mut self) -> Option<u32> {
        if self.buckets[0].is_empty() {
            let next = self.buckets.iter().position(|b| !b.is_empty())?;
            let keys = std::mem::take(&mut self.buckets[next]);
            self.last = *keys.iter().min()?;
            keys.iter().for_each(|&k| self.file(k));
            // Its room serves again.
            self.buckets[next] = keys;
            self.buckets[next].clear();
        }
        self.buckets[0].pop().map(|k| k as u32)
    }
}

/// Routes every land cell to the sea, crossing depressions through their lowest outlet.
/// `sinks` are land cells where water may also end, such as the bottom of closed basins.
pub fn route_drainage(mesh: &SphereMesh, elevation_m: &[f32], sinks: &[u32]) -> Drainage {
    let n = elevation_m.len();
    let is_land = |i: usize| elevation_m[i] > 0.0;
    // Cells of ~10 km make plains so even that rivers would follow their rows: chance turns them aside.
    let fine = mesh.avg_edge_rad < BROAD_RAD;
    let least_drop = |j: usize| if fine { MIN_DROP_M * (5.0 * hash01(j as u32) - 2.5).exp() } else { MIN_DROP_M };
    let mut filled: Vec<f32> = elevation_m.iter().map(|h| h.max(0.0)).collect();
    let mut visited = vec![false; n];
    let mut order = Vec::with_capacity(n);
    let mut heap = Rising::new();
    for i in 0..n {
        if !is_land(i) && mesh.neighbors_of(i).iter().any(|&nb| is_land(nb as usize)) {
            heap.push(0.0, i as u32);
        }
    }
    for &s in sinks {
        visited[s as usize] = true;
        heap.push(filled[s as usize], s);
    }
    while let Some(c) = heap.pop() {
        let i = c as usize;
        if is_land(i) {
            order.push(c);
        }
        for &nb in mesh.neighbors_of(i) {
            let j = nb as usize;
            if is_land(j) && !visited[j] {
                visited[j] = true;
                filled[j] = elevation_m[j].max(filled[i] + least_drop(j));
                heap.push(filled[j], nb);
            }
        }
    }

    let chance = |a: u32, b: u32| if fine { 0.4 + 1.2 * hash01(a ^ b.rotate_left(15)) } else { 1.0 };
    let mut receiver: Vec<u32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let (mut steepest, mut to) = (0.0f32, i as u32);
            for &nb in mesh.neighbors_of(i).iter().filter(|_| visited[i]) {
                let slope = (filled[i] - filled[nb as usize]) / hop(mesh, i, nb as usize) * chance(i as u32, nb);
                if slope > steepest {
                    (steepest, to) = (slope, nb);
                }
            }
            to
        })
        .collect();
    for &s in sinks {
        receiver[s as usize] = s;
    }
    Drainage { receiver, order, filled }
}

/// The land cells, still after their receivers, but one river after the other: neighbors lie close in memory, which makes
/// all that follows the water twice as fast on millions of cells.
fn by_basin(net: &Drainage) -> Vec<u32> {
    if net.order.is_empty() {
        return Vec::new(); // no sea to flow to
    }
    let flows = |c: u32| net.receiver[c as usize] != c;
    // Cells that flow into cell `i`: `donors[start[i]..start[i + 1]]`
    let mut start = vec![0u32; net.receiver.len() + 1];
    net.order.iter().filter(|&&c| flows(c)).for_each(|&c| start[net.receiver[c as usize] as usize + 1] += 1);
    for i in 1..start.len() {
        start[i] += start[i - 1];
    }
    let mut donors = vec![0u32; start[start.len() - 1] as usize];
    let mut next = start.clone();
    for &c in net.order.iter().filter(|&&c| flows(c)) {
        let at = &mut next[net.receiver[c as usize] as usize];
        donors[*at as usize] = c;
        *at += 1;
    }
    let mut order = Vec::with_capacity(net.order.len());
    let mut left: Vec<u32> = Vec::new();
    for root in 0..net.receiver.len() {
        let up = |i: usize| &donors[start[i] as usize..start[i + 1] as usize];
        if net.receiver[root] as usize != root || (up(root).is_empty() && net.filled[root] <= 0.0) {
            continue;
        }
        if net.filled[root] > 0.0 {
            order.push(root as u32);
        }
        left.extend_from_slice(up(root));
        while let Some(c) = left.pop() {
            order.push(c);
            left.extend_from_slice(up(c as usize));
        }
    }
    debug_assert_eq!(order.len(), net.order.len());
    order
}

/// Deterministic pseudo-random number in `[0, 1)`.
fn hash01(x: u32) -> f32 {
    let mut v = x.wrapping_mul(0x9E37_79B1);
    v = (v ^ (v >> 15)).wrapping_mul(0x2C1B_3C6D);
    v = (v ^ (v >> 12)).wrapping_mul(0x297A_2D39);
    ((v ^ (v >> 15)) >> 8) as f32 / (1u32 << 24) as f32
}

/// Sums `local` over everything upstream of each land cell (the cell included).
pub fn accumulate(drainage: &Drainage, elevation_m: &[f32], local: impl Fn(usize) -> f32) -> Vec<f32> {
    let mut acc = vec![0.0f32; elevation_m.len()];
    for &c in &drainage.order {
        acc[c as usize] = local(c as usize);
    }
    for &c in drainage.order.iter().rev() {
        let r = drainage.receiver[c as usize] as usize;
        if r != c as usize && elevation_m[r] > 0.0 {
            acc[r] += acc[c as usize];
        }
    }
    acc
}

/// Water leaving the ground for rivers, in m per year: what rain leaves after evaporation
/// (Turc's formula). Hot dry lands keep almost nothing.
#[inline]
pub fn runoff(moisture: f32, temperature_c: f32) -> f32 {
    let rain = precipitation_mm(moisture);
    // Even deserts drain a little of their rare storms.
    (rain - land_evaporation_mm(rain, temperature_c)).max(0.03 * rain) / 1000.0
}

/// Water that the air can take from a wet surface, in mm per year.
#[inline]
pub fn evaporation_capacity_mm(temperature_c: f32) -> f32 {
    let t = temperature_c.clamp(-15.0, 35.0);
    (300.0 + 25.0 * t + 0.05 * t * t * t).max(30.0)
}

#[inline]
pub fn land_evaporation_mm(rain_mm: f32, temperature_c: f32) -> f32 {
    let dryness = rain_mm / evaporation_capacity_mm(temperature_c);
    rain_mm / (0.9 + dryness * dryness).sqrt().max(1.0)
}

#[inline]
fn hop(mesh: &SphereMesh, i: usize, j: usize) -> f32 {
    (mesh.positions[i] - mesh.positions[j]).length().max(1e-6)
}

/// Relief being eroded.
#[derive(Clone)]
pub struct Eroded {
    pub elevation: ElevationState,
    pub traces: ErosionTraces,
}

impl Eroded {
    pub fn untouched(raw: &ElevationState) -> Self {
        let n = raw.elevation_m.len();
        Self {
            elevation: raw.clone(),
            traces: ErosionTraces { glacial: vec![0.0; n], sediment_m: vec![0.0; n] },
        }
    }
}

/// Runs `steps` of the `STEPS` steps of erosion under the annual `climate` of the relief `start`.
/// Land stays land and sea stays sea.
pub fn run_erosion(
    mesh: &SphereMesh,
    params: &WorldParams,
    // Rocks, and the relief before any erosion: what is gone tells which bed is bare.
    (geology, raw): (&GeologyState, &ElevationState),
    start: &Eroded,
    climate: &ClimateState,
    steps: std::ops::Range<usize>,
) -> Eroded {
    let strength = params.erosion.strength;
    if strength <= 0.0 {
        return start.clone();
    }
    let n = mesh.cell_count();
    let start_h = &start.elevation.elevation_m;
    let mut h = start_h.clone();
    let mut traces = start.traces.clone();

    let mean_area = mesh.areas.iter().sum::<f32>() / n as f32;
    let area: Vec<f32> = mesh.areas.iter().map(|a| a / mean_area).collect();
    let cell_size = (4.0 * std::f32::consts::PI / n as f32).sqrt();
    let step_incision = INCISION * strength / STEPS as f32;
    let step_scouring = SCOURING * strength * params.erosion.glacial / STEPS as f32;
    // Cells of 60 km in cells of this mesh: only glaciers as large as theirs leave wide troughs, or all mountains would
    // be smooth.
    let wide_area = (BROAD_RAD / mesh.avg_edge_rad).max(1.0).powi(2);
    let lapse = params.climate.lapse_rate_c_per_km / 1000.0;
    let last_step = steps.end == STEPS;
    let tables = RockTables::get();

    for step in steps {
        crate::stop::check();
        // Peaks warm up as they are worn down.
        let temp = |i: usize| climate.temperature_c[i] + lapse * (start_h[i] - h[i]).max(0.0);
        let temps: Vec<f32> = (0..n).into_par_iter().map(temp).collect();
        // Hard rocks stand out while soft ones are worn into basins.
        let rock: Vec<_> = (0..n)
            .into_par_iter()
            .map(|i| if h[i] > 0.0 { wear(tables, geology.suite[i], raw.elevation_m[i] - h[i], climate.moisture[i]) } else { Wear { erodibility: 1.0, stability: 1.0 } })
            .collect();

        let mut net = route_drainage(mesh, &h, &[]);
        if mesh.avg_edge_rad < BROAD_RAD {
            net.order = by_basin(&net);
        }
        let discharge = accumulate(&net, &h, |i| area[i] * runoff(climate.moisture[i], temps[i]));
        let upstream_area = accumulate(&net, &h, |i| area[i]);
        let ice = if step_scouring > 0.0 { flow_ice(&net, &h, &area, climate, &temps) } else { vec![0.0; n] };

        // Implicit incision from the river mouths upward: stable, and never digs below the receiver.
        let mut sediment = vec![0.0f32; n];
        // Depth of standing water, measured before digging: fresh cuts are not lakes to refill.
        let lake_depth: Vec<f32> = (0..n).map(|i| net.filled[i] - h[i]).collect();
        let mut lowest_donor = vec![f32::MAX; n];
        for &c in &net.order {
            let i = c as usize;
            let r = net.receiver[i] as usize;
            let base = h[r].max(0.0);
            // Glaciers frozen to their bed do not slide: the coldest land is preserved.
            let sliding = smoothstep(-36.0, -20.0, temps[i] - ICE_AGE_COOLING_C);
            let scouring = step_scouring * sliding * ice[i].powf(0.4);
            if ice[i] > 0.0 {
                let mark = smoothstep(0.02, 0.35, ice[i] / wide_area) * sliding * (strength * params.erosion.glacial).min(1.0)
                    // Tongues that reach mild lands melt too fast to reshape their valley.
                    * smoothstep(MILD_C.1, MILD_C.0, climate.temperature_c[i]);
                traces.glacial[i] = traces.glacial[i].max(mark);
            }
            if lake_depth[i] <= 1.0 && h[i] > base {
                let f = (step_incision * discharge[i].sqrt() + scouring) * rock[i].erodibility * cell_size / hop(mesh, i, r);
                let carved = (h[i] + f * base) / (1.0 + f);
                sediment[i] = (h[i] - carved) * area[i];
                traces.sediment_m[i] = (traces.sediment_m[i] - (h[i] - carved)).max(0.0);
                h[i] = carved;
            }
            lowest_donor[r] = lowest_donor[r].min(h[i]);
        }

        // Sediment travels downstream, filling lakes first and settling where rivers slow down.
        for &c in net.order.iter().rev() {
            let i = c as usize;
            let r = net.receiver[i] as usize;
            let deposit = if lake_depth[i] > 1.0 {
                sediment[i].min(lake_depth[i] * area[i])
            } else if lowest_donor[i] < f32::MAX {
                let room = 0.5 * (lowest_donor[i] - h[i]).max(0.0) * area[i];
                (DEPOSITION * sediment[i] * area[i] / upstream_area[i]).min(room)
            } else {
                0.0
            };
            h[i] += deposit / area[i];
            traces.sediment_m[i] += deposit / area[i];
            sediment[r] += sediment[i] - deposit;
        }
        if mesh.avg_edge_rad < BROAD_RAD {
            spread_silt(mesh, &mut h, &lake_depth, (last_step && step + 1 == STEPS).then_some(WorldSeed::from_str(&params.seed)));
        }
        for i in 0..n {
            if h[i] < DELTA_TOP_M && sediment[i] > 0.0 {
                h[i] = (h[i] + sediment[i] / area[i]).min(DELTA_TOP_M);
            }
        }

        crumble_slopes(mesh, &mut h, &area, &temps, |i| rock[i].stability, (strength * params.erosion.thermal).min(2.0));
        if last_step && step + 1 == STEPS && step_scouring > 0.0 {
            dig_hollows(mesh, WorldSeed::from_str(&params.seed), &net, &mut h, &ice, |i| rock[i].erodibility, strength * params.erosion.glacial);
        }
        if last_step && step + 1 == STEPS {
            if mesh.avg_edge_rad < BROAD_RAD {
                sink_wide_basins(mesh, &net, &mut h, climate);
            } else {
                sink_highland_basins(mesh, &mut h, climate);
            }
        }
    }

    let max_land = h.iter().copied().fold(1.0f32, f32::max);
    Eroded {
        elevation: ElevationState {
            land_norm: h.iter().map(|&e| (e / max_land).clamp(0.0, 1.0)).collect(),
            elevation_m: h,
            sea_level_offset_m: start.elevation.sea_level_offset_m,
        },
        traces,
    }
}

/// Silt spreads all over the bottom of lakes. On fine cells, it would else build dykes one cell wide along the way of the
/// water, from one shore to the other.
/// In the end, given the seed, currents leave banks & channels in it: they shape the shores of the lakes that dry up.
fn spread_silt(mesh: &SphereMesh, h: &mut [f32], lake_depth: &[f32], end: Option<WorldSeed>) {
    const PASSES: usize = 12;
    // Dykes that are there already are washed away too.
    let deep = |i: usize| h[i] > 0.0 && lake_depth[i] > 1.0;
    let wet: Vec<bool> = (0..h.len()).into_par_iter().map(|i| deep(i) || (h[i] > 0.0 && mesh.neighbors_of(i).iter().filter(|&&nb| deep(nb as usize)).count() > 2)).collect();
    let under: Vec<u32> = (0..h.len() as u32).filter(|&i| wet[i as usize]).collect();
    for _ in 0..PASSES {
        let bottom: Vec<f32> = under
            .par_iter()
            .map(|&c| {
                let here = h[c as usize];
                let around = mesh.neighbors_of(c as usize).iter().map(|&nb| nb as usize).filter(|&nb| wet[nb]);
                here + around.map(|nb| h[nb] - here).sum::<f32>() / 7.0
            })
            .collect();
        under.iter().zip(bottom).for_each(|(&c, m)| h[c as usize] = m);
    }
    if let Some(seed) = end {
        let banks = Noise3D::new(seed.stage_u64("lake_banks"));
        for &c in &under {
            let i = c as usize;
            h[i] = (h[i] + 40.0 * banks.fbm(mesh.positions[i], 4, 85.0, 2.1, 0.6) * smoothstep(0.0, 25.0, lake_depth[i])).max(0.5);
        }
    }
}

/// Ice crossing each land cell during ice ages, in cells x m per year: snow that never melts,
/// carried down until warmer valleys melt it.
fn flow_ice(net: &Drainage, h: &[f32], area: &[f32], climate: &ClimateState, temps: &[f32]) -> Vec<f32> {
    let mut ice = vec![0.0f32; h.len()];
    for &c in net.order.iter().rev() {
        let i = c as usize;
        let t = temps[i] - ICE_AGE_COOLING_C;
        let snow = precipitation_mm(climate.moisture[i]) / 1000.0 * smoothstep(2.0, -6.0, t);
        let melt = MELT_M_PER_C * (t - MELT_START_C).max(0.0);
        ice[i] = (ice[i] + area[i] * (snow - melt)).max(0.0);
        let r = net.receiver[i] as usize;
        if r != i && h[r] > 0.0 {
            ice[r] += ice[i];
        }
    }
    ice
}

/// Rockfalls: the part of each drop beyond the stable slope slides onto the lower cells. The
/// amount of rock on land is conserved.
fn crumble_slopes(mesh: &SphereMesh, h: &mut [f32], area: &[f32], temps: &[f32], stability: impl Fn(usize) -> f32, strength: f32) {
    if strength <= 0.0 {
        return;
    }
    let steepest = STABLE_SLOPE * steeper(mesh);
    let mut change = vec![0.0f32; h.len()];
    for i in 0..h.len() {
        if h[i] <= 0.0 {
            continue;
        }
        // Water freezing in the cracks breaks rocks most where it freezes & thaws often.
        let frost = (-((temps[i] + 2.0) / 7.0).powi(2)).exp();
        let stable = steepest * stability(i) * (1.0 - 0.35 * frost);
        let excess = |j: usize| {
            if h[j] > 0.0 { (h[i] - h[j] - stable * hop(mesh, i, j)).max(0.0) } else { 0.0 }
        };
        let nbs = mesh.neighbors_of(i);
        let total: f32 = nbs.iter().map(|&j| excess(j as usize)).sum();
        if total <= 0.0 {
            continue;
        }
        let largest = nbs.iter().map(|&j| excess(j as usize)).fold(0.0, f32::max);
        // A quarter of the excess per step at most, so that slopes settle without oscillating.
        let slide = 0.125 * strength * largest * area[i];
        change[i] -= slide;
        for &j in nbs {
            change[j as usize] += slide * excess(j as usize) / total;
        }
    }
    for i in 0..h.len() {
        h[i] += change[i] / area[i];
    }
}

/// Basins between high ranges sink while the ranges rise, and keep the water that the summits wring
/// out of the clouds: great lakes where it rains enough (Titicaca), salt flats elsewhere (Uyuni).
fn sink_highland_basins(mesh: &SphereMesh, h: &mut [f32], climate: &ClimateState) {
    let ring = |i: usize| mesh.neighbors_of(i).iter().map(|&nb| nb as usize);
    // A place & its lowest neighbor sink below the lowest pass around both, if that pass is high.
    let mut sites: Vec<(f32, usize, usize, f32)> = (0..h.len())
        .filter(|&i| h[i] > HIGHLAND_M)
        .filter_map(|i| {
            let low = ring(i).min_by(|&a, &b| h[a].total_cmp(&h[b]).then(a.cmp(&b)))?;
            let rim = || ring(i).chain(ring(low)).filter(|&k| k != i && k != low);
            let pass = rim().map(|k| h[k]).fold(f32::MAX, f32::min);
            let above = rim().filter(|&k| h[k] > pass + 200.0).count() as f32 / rim().count() as f32;
            let kept = pass > 0.85 * HIGHLAND_M && pass > h[i] - 450.0 && above > 0.35;
            kept.then(|| (climate.moisture[i] + 0.00012 * pass, i, low, pass))
        })
        .collect();
    sites.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut taken: Vec<usize> = Vec::new();
    // Most of them where it rains, a few in the dry shadow of the ranges.
    let (wet, dry) = (HIGHLAND_BASINS * 3 / 4, HIGHLAND_BASINS);
    let mut settle = |limit: usize, order: &mut dyn Iterator<Item = &(f32, usize, usize, f32)>| {
        for &(_, i, low, pass) in order {
            if taken.len() == limit {
                break;
            }
            if taken.iter().any(|&t| (mesh.positions[t] - mesh.positions[i]).length() < HIGHLAND_SPACING) {
                continue;
            }
            taken.push(i);
            h[i] = h[i].min(pass - HIGHLAND_DEPTH_M);
            h[low] = h[low].min(pass - 0.6 * HIGHLAND_DEPTH_M);
        }
    };
    settle(wet, &mut sites.iter());
    settle(dry, &mut sites.iter().rev());
}

/// The same where cells are so fine that a basin holds dozens of them: it spreads over the gentle ground upstream of a
/// high plain that greater heights surround.
fn sink_wide_basins(mesh: &SphereMesh, net: &Drainage, h: &mut [f32], climate: &ClimateState) {
    const CELLS: (f32, f32) = (18.0, 80.0);
    let upstream = accumulate(net, h, |_| 1.0);
    let mut sites: Vec<(f32, usize)> = (0..h.len())
        .into_par_iter()
        .filter(|&i| {
            let r = net.receiver[i] as usize;
            if h[i] < HIGHLAND_M || r == i || upstream[i] < CELLS.0 || h[i] - h[r] > 60.0 {
                return false;
            }
            // Some 40 km around
            let far: Vec<usize> = mesh.neighbors_of(i).iter().map(|&nb| {
                let way = mesh.positions[nb as usize] - mesh.positions[i];
                mesh.nearest_cell_from((mesh.positions[i] + way * 4.0).normalize(), nb as usize)
            }).collect();
            far.iter().filter(|&&k| h[k] > h[i] + 250.0).count() * 2 >= far.len()
        })
        .map(|i| (climate.moisture[i] + 0.00012 * h[i], i))
        .collect();
    sites.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut taken: Vec<usize> = Vec::new();
    // Most of them where it rains, a few in the dry shadow of the ranges.
    for (limit, wet) in [(HIGHLAND_BASINS * 3 / 4, true), (HIGHLAND_BASINS, false)] {
        for k in 0..sites.len() {
            let i = sites[if wet { k } else { sites.len() - 1 - k }].1;
            if taken.len() >= limit {
                break;
            }
            if taken.iter().any(|&t| (mesh.positions[t] - mesh.positions[i]).length() < HIGHLAND_SPACING) {
                continue;
            }
            let r = net.receiver[i] as usize;
            let mut size = Rng64::new(i as u64 ^ 0x7171_CACA);
            let size = CELLS.0 + (CELLS.1 - CELLS.0) * size.next_f32();
            let sill = h[i].min(h[r]);
            let basin = spread_upstream(mesh, h, i, size, |k| k != r && h[k] < sill + 420.0 && h[k] > 0.5 * sill, |from, k| {
                (sill + 420.0 - h[k]) * if net.receiver[k] as usize == from { 1.5 } else { 1.0 } - 4.0e4 * (mesh.positions[k] - mesh.positions[i]).length()
            });
            if (basin.len() as f32) < CELLS.0 {
                continue;
            }
            taken.push(i);
            for (n, &k) in basin.iter().enumerate() {
                let depth = HIGHLAND_DEPTH_M * (1.0 - 0.7 * n as f32 / basin.len() as f32);
                h[k] = h[k].min(sill - depth);
            }
        }
    }
}

/// Up to `size` neighboring cells from `start` on, those with the most `pull` first, among those that `fits` accepts.
/// `pull` is told from which cell each one is reached.
fn spread_upstream(mesh: &SphereMesh, h: &[f32], start: usize, size: f32, fits: impl Fn(usize) -> bool, pull: impl Fn(usize, usize) -> f32) -> Vec<usize> {
    let ring = |i: usize| mesh.neighbors_of(i).iter().map(|&nb| nb as usize);
    let (mut patch, mut edge) = (vec![start], Vec::new());
    let mut seen = std::collections::HashSet::from([start]);
    while (patch.len() as f32) < size {
        let from = patch[patch.len() - 1];
        for k in ring(from) {
            if !seen.insert(k) {
                // Already on the edge, maybe with less pull from there
                if let Some(e) = edge.iter_mut().find(|e: &&mut (f32, usize)| e.1 == k) {
                    e.0 = e.0.max(pull(from, k));
                }
            } else if fits(k) && ring(k).all(|n| h[n] > 0.0) {
                edge.push((pull(from, k), k));
            }
        }
        let Some(best) = (0..edge.len()).max_by(|&a, &b| edge[a].0.total_cmp(&edge[b].0).then(edge[b].1.cmp(&edge[a].1))) else { break };
        patch.push(edge.swap_remove(best).1);
    }
    patch
}

/// Where glaciers merge, or leave hard rock for soft one, they dig below their outlet & leave a lake when they melt.
/// As on Earth, lakes come in districts, most of them small & a few very large, long in the way of the ice.
fn dig_hollows(mesh: &SphereMesh, seed: WorldSeed, net: &Drainage, h: &mut [f32], ice: &[f32], softness: impl Fn(usize) -> f32, strength: f32) {
    // Two largest glaciers reaching each cell.
    let mut inflow = vec![(0.0f32, 0.0f32); h.len()];
    for &c in &net.order {
        let (q, r) = (ice[c as usize], net.receiver[c as usize] as usize);
        let (a, b) = inflow[r];
        inflow[r] = if q > a { (q, a) } else { (a, b.max(q)) };
    }
    let districts = Noise3D::new(seed.stage_u64("lake_districts"));
    let salt = seed.stage_u64("glacial_lakes");
    // Lakes keep their size whatever that of cells, and there are more places for small ones.
    let grain = (BROAD_RAD / mesh.avg_edge_rad).max(1.0);
    let (gentle, largest) = (160.0 * steeper(mesh) / grain, HOLLOW_LARGEST * grain * grain);
    let likely = HOLLOW_ODDS * if grain > 1.0 { 0.3 } else { 1.0 };
    // Rock gives way in some places & not in others: no shore follows the rows of cells.
    let give = |k: usize| if grain > 1.0 { (5.0 * districts.fbm(mesh.positions[k], 3, 75.0, 2.1, 0.6)).exp() } else { 1.0 };
    let mut sites: Vec<(f32, u32)> = net.order.iter().copied().filter_map(|c| {
        let i = c as usize;
        let r = net.receiver[i] as usize;
        // Only where the valley is gentle: steep ones drain anyway.
        if ice[i] <= 0.8 || h[r] <= 4.0 || h[i] - h[r] > gentle {
            return None;
        }
        let mut rng = Rng64::new(salt ^ (c as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let (a, b) = inflow[i];
        let merging = smoothstep(0.15, 0.8, b / a.max(1e-6));
        let soft = smoothstep(1.05, 1.6, softness(i) / softness(r).max(1e-3));
        let district = smoothstep(-0.12, 0.38, districts.fbm(mesh.positions[i], 3, 4.5, 2.2, 0.5));
        let odds = likely * strength.min(1.5) * (0.04 + 0.96 * district * district) * (0.35 + 0.45 * merging + 0.6 * soft);
        if rng.next_f32() > odds {
            return None;
        }
        // Areas follow a power law, as those of the lakes of the Earth: each size is ~2 times rarer than its half.
        let cells = HOLLOW_SMALLEST * (1.0 - rng.next_f32()).max(1e-4).powf(-1.0 / 0.85);
        // Only thick ice digs the largest.
        Some((cells.min(1.0 + 3.0 * ice[i].sqrt()).min(largest), c))
    }).collect();
    sites.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));

    // Land around a lake, that keeps it apart from the next one
    let mut taken = vec![false; h.len()];
    let ring = |i: usize| mesh.neighbors_of(i).iter().map(|&nb| nb as usize);
    for (size, c) in sites {
        let i = c as usize;
        let r = net.receiver[i] as usize;
        if taken[i] || taken[r] {
            continue;
        }
        let sill = h[i].min(h[r]);
        // Up the valleys where most ice came from, over ground that is not much higher.
        let rise = 220.0 * steeper(mesh) / grain;
        let follow = if grain > 1.0 { 1.15 } else { 1.6 };
        let lake = spread_upstream(mesh, h, i, size.round(), |k| k != r && !taken[k] && h[k] > 4.0 && h[k] < sill + rise, |from, k| {
            ice[k].max(0.0).powf(0.4) * (1.0 - (h[k] - sill).max(0.0) / (300.0 / 220.0 * rise)) * if net.receiver[k] as usize == from { follow } else { 1.0 }
                * give(k)
        });
        // Deepest at the foot of the ice, shallow at the head.
        let last = lake.len();
        for (n, &k) in lake.iter().enumerate() {
            let depth = if last == 1 { crate::lakes::lone_hollow_m(size) } else { HOLLOW_M * (1.0 - 0.8 * n as f32 / last as f32) };
            h[k] = h[k].min((sill - depth).max(2.0));
        }
        for &k in &lake {
            taken[k] = true;
            ring(k).for_each(|nb| taken[nb] = true);
        }
    }
}
