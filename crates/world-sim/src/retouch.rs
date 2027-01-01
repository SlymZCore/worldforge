//! Carries what was changed by hand over to the cells, once the world is done & before its rivers & lakes are worked out.
//!
//! Rain, plates & erosion know nothing of it: the ground is as the user wants it, and water makes do with it.

use crate::erosion::Flood;
use rayon::prelude::*;
use std::f32::consts::TAU;
use std::sync::Arc;
use world_core::math::smoothstep;
use world_core::{ClimateState, ElevationState, Hand, SphereMesh, Stroke, Touch, Vec3, WorldParams, WorldSeed};

pub struct Retouched {
    pub elevation: Arc<ElevationState>,
    pub raw_elevation: Arc<ElevationState>,
    /// Climate of the year as water finds it: colder where the ground is higher than it was.
    pub climate: Arc<ClimateState>,
    pub hand: Hand,
    /// Height that each cell owes to the brush (m).
    pub lifts: Vec<f32>,
}

/// Passes that even out the ground under the brush: ~5 cells around weigh on each one.
const PASSES: usize = 60;
/// Water stands on the ground, not in the sea, at the bottom of a pit dug inland (m).
const PIT_M: f32 = 1.0;
/// Hollows behind a dam made by hand fill with silt up to the first depth; from the second one on, they hold a lake (m).
const SILT_M: (f32, f32) = (60.0, 120.0);

pub fn retouch(mesh: &SphereMesh, params: &WorldParams, edits: &[Stroke], elevation: &ElevationState, raw: &ElevationState, climate: &ClimateState) -> Retouched {
    let hand = Hand::new(edits, WorldSeed::from_str(&params.seed), params.planet.radius_km);
    let before = &elevation.elevation_m;
    // Finest bumps that cells can hold
    let nyquist = 0.5 / mesh.avg_edge_rad;
    let touch = |p: Vec3| hand.at([p.x, p.y, p.z].map(f64::from), nyquist);
    // Smaller than a cell, a stroke only counts for its share of it.
    let lifts: Vec<f32> = mesh.positions.par_iter().map(|&p| {
        // `nears` looks further than these rings, but on the widest cells.
        if mesh.avg_edge_rad < 0.03 && !hand.nears(p) {
            return 0.0;
        }
        let (east, north) = p.tangent_basis();
        let ring = |count: usize, far: f32| {
            (0..count).map(move |k| {
                let (sin, cos) = (TAU * k as f32 / count as f32).sin_cos();
                (p + (east * cos + north * sin) * (far * mesh.avg_edge_rad)).normalize()
            })
        };
        let all = std::iter::once(p).chain(ring(6, 0.22)).chain(ring(12, 0.42));
        all.map(|q| touch(q).lift_m).sum::<f32>() / 19.0
    }).collect();
    crate::stop::check();
    let own: Vec<Touch> = mesh.positions.par_iter().map(|&p| touch(p)).collect();

    let mut h = before.clone();
    even_out(mesh, &own, &mut h);
    h.par_iter_mut().zip(&lifts).for_each(|(h, lift)| *h += lift);
    raise_pits(mesh, before, &mut h);
    // A hill beside a river must not flood the plain above it, nor rough ground be a crowd of ponds: silt makes up for
    // small dams. What was dug stays a hollow, and so do those of before.
    let (former, full) = (Flood::new(mesh, before).filled(), Flood::new(mesh, &h).filled());
    h.par_iter_mut().enumerate().filter(|(_, h)| **h > 0.0).for_each(|(i, h)| {
        let depth = full[i] - *h;
        if depth > 2.0 && own[i].dug_m < 1.0 && (own[i].rough > 0.05 || former[i] - before[i] < 1.0) {
            // A trace of the relief tells water where to go.
            *h += 0.96 * depth * (1.0 - smoothstep(SILT_M.0, SILT_M.1, depth));
        }
    });
    dry_flats(mesh, &own, &mut h);

    let lapse = params.climate.lapse_rate_c_per_km / 1000.0;
    let mut climate = climate.clone();
    climate.temperature_c.par_iter_mut().zip(h.par_iter().zip(before)).for_each(|(t, (h, b))| *t -= lapse * (h.max(0.0) - b.max(0.0)));
    // Rocks move along with the ground.
    let raw_h: Vec<f32> = raw.elevation_m.iter().zip(h.iter().zip(before)).map(|(r, (h, b))| r + h - b).collect();
    let state = |h: Vec<f32>, old: &ElevationState| {
        let highest = h.iter().copied().fold(1.0f32, f32::max);
        Arc::new(ElevationState { land_norm: h.iter().map(|&e| (e / highest).clamp(0.0, 1.0)).collect(), elevation_m: h, sea_level_offset_m: old.sea_level_offset_m })
    };
    Retouched { raw_elevation: state(raw_h, raw), elevation: state(h, elevation), climate: Arc::new(climate), hand, lifts }
}

/// Brings the ground closer to the mean of its surroundings where the brush smoothed it.
fn even_out(mesh: &SphereMesh, own: &[Touch], h: &mut [f32]) {
    let under: Vec<u32> = (0..h.len() as u32).filter(|&i| own[i as usize].smooth > 0.0).collect();
    if under.is_empty() {
        return;
    }
    let mut even = h.to_vec();
    for _ in 0..PASSES {
        let next: Vec<f32> = under.par_iter().map(|&i| {
            let nbs = mesh.neighbors_of(i as usize);
            let around = nbs.iter().map(|&nb| even[nb as usize]).sum::<f32>() / nbs.len() as f32;
            0.35 * even[i as usize] + 0.65 * around
        }).collect();
        under.iter().zip(next).for_each(|(&i, v)| even[i as usize] = v);
    }
    for i in under {
        let i = i as usize;
        h[i] += (even[i] - h[i]) * own[i].smooth;
    }
}

/// Plains lie a hand below their way out, a trace of the hollows that silt has filled: a lake dug there must not drown them.
fn dry_flats(mesh: &SphereMesh, own: &[Touch], h: &mut [f32]) {
    const TRACE_M: f32 = 4.0;
    let mut next: Vec<u32> = (0..h.len() as u32).filter(|&i| own[i as usize].dug_m >= 1.0 && h[i as usize] > 0.0).collect();
    if next.is_empty() {
        return;
    }
    let full = Flood::new(mesh, h).filled();
    while let Some(i) = next.pop() {
        for &nb in mesh.neighbors_of(i as usize) {
            let j = nb as usize;
            if own[j].dug_m < 1.0 && h[j] > 0.0 && full[j] > h[j] && full[j] - h[j] < TRACE_M {
                h[j] = full[j];
                next.push(nb);
            }
        }
    }
}

/// Former land dug below the sea only becomes sea where it opens on it: elsewhere, it is a hollow for a lake.
fn raise_pits(mesh: &SphereMesh, before: &[f32], h: &mut [f32]) {
    let dug: Vec<u32> = (0..h.len() as u32).filter(|&i| before[i as usize] > 0.0 && h[i as usize] <= 0.0).collect();
    let mut dry: std::collections::HashSet<u32> = dug.iter().copied().collect();
    let is_sea = |i: u32| before[i as usize] <= 0.0 && h[i as usize] <= 0.0;
    let mut flooded: Vec<u32> = dug.iter().copied().filter(|&i| mesh.neighbors_of(i as usize).iter().any(|&nb| is_sea(nb))).collect();
    while let Some(i) = flooded.pop() {
        if dry.remove(&i) {
            flooded.extend(mesh.neighbors_of(i as usize).iter().filter(|nb| dry.contains(nb)));
        }
    }
    for i in dry {
        h[i as usize] = PIT_M;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WorldPipeline, WorldSnapshot};
    use world_core::Tool;

    fn stroke(tool: Tool, w: &WorldSnapshot, cell: usize, radius_km: f32, amount: f32) -> Stroke {
        let (lat, lon) = w.mesh.positions[cell].to_lat_lon();
        Stroke { tool, radius_km, hardness: 0.4, amount, biome: None, path: vec![[f64::from(lat).to_degrees(), f64::from(lon).to_degrees()]] }
    }

    #[test]
    fn water_makes_do_with_what_is_changed_by_hand() {
        let mut pipe = WorldPipeline::new();
        let mut params = WorldParams::default();
        let before = pipe.generate(params.clone());
        let (mesh, h) = (&before.mesh, &before.elevation.elevation_m);
        let km = |a: usize, b: usize| (mesh.positions[a] - mesh.positions[b]).length() * 6371.0;
        let inland = |i: usize| {
            let down = (0..4).fold(i, |c, _| before.rivers.receiver[c] as usize);
            h[i] > 0.0 && h[down] > 0.0 && before.rivers.receiver[down] as usize != down && before.lakes.lake_at(i).is_none()
        };
        // A mountain in the way of the largest river, then a wide & a narrow pit in rainy lands
        let river = (0..h.len()).filter(|&i| inland(i)).max_by(|&a, &b| before.hydro.discharge_m3s[a].total_cmp(&before.hydro.discharge_m3s[b])).unwrap();
        let rainy = |i: usize| inland(i) && before.annual_climate.moisture[i] > 0.6 && (100.0..500.0).contains(&h[i]);
        let wide = (0..h.len()).find(|&i| rainy(i) && km(i, river) > 3000.0).unwrap();
        let narrow = (0..h.len()).find(|&i| rainy(i) && km(i, river).min(km(i, wide)) > 1500.0).unwrap();
        params.edits = vec![stroke(Tool::Raise, &before, river, 150.0, 3000.0), stroke(Tool::Raise, &before, wide, 130.0, -600.0), stroke(Tool::Raise, &before, narrow, 8.0, -90.0)];

        // At once, but for water
        let late = before.with_edits(params.edits.clone());
        assert!(late.water_is_late() && Arc::ptr_eq(&late.rivers, &before.rivers) && !before.water_is_late());
        let after = pipe.generate(params.clone());
        assert!(!after.water_is_late() && after.hand.moves == late.hand.moves);
        let now = &after.elevation.elevation_m;
        assert!(now[river] - h[river] > 2500.0, "{} then {}", h[river], now[river]);
        let (old, new) = (before.hydro.discharge_m3s[river], after.hydro.discharge_m3s[river]);
        assert!(new < 0.05 * old, "{old} m3/s, still {new} m3/s over the mountain");
        assert!(after.lakes.lake_at(wide).is_some(), "no lake {} m deep in a pit", h[wide] - now[wide]);
        let p = mesh.positions[narrow];
        let brim_m = before.rivers.coast.ground_m(mesh, p, narrow);
        let pond = after.rivers.coast.ponds.sample(p, brim_m - 90.0, 0.0).expect("a lake in the narrow pit");
        assert!(pond.water && pond.level_m < brim_m, "{pond:?} in a pit 90 m below {brim_m} m");
        assert_eq!(after.rivers.coast.ground_m(mesh, p, narrow), pond.level_m, "brooks take the lake for ground");

        // The rest of the world does not move, and all water still ends somewhere.
        let far = |i: usize| [river, wide, narrow].iter().all(|&c| km(i, c) > 1200.0);
        assert!((0..h.len()).filter(|&i| far(i)).all(|i| now[i] == h[i]));
        for start in (0..h.len()).filter(|&i| now[i] > 0.0) {
            let mut at = start;
            let mut steps = 0;
            while now[at] > 0.0 && after.rivers.receiver[at] as usize != at {
                at = after.rivers.receiver[at] as usize;
                steps += 1;
                assert!(steps < 5000, "water of cell {start} runs in circles");
            }
        }

        // Plants move no water, and nothing is left once all is undone.
        let edits = std::mem::take(&mut params.edits);
        params.edits = edits.into_iter().chain([stroke(Tool::Trees, &before, wide, 300.0, 1.0)]).collect();
        assert!(Arc::ptr_eq(&pipe.generate(params.clone()).rivers, &after.rivers));
        params.edits.clear();
        let undone = pipe.generate(params);
        assert!(undone.elevation.elevation_m == *h && undone.rivers.receiver == before.rivers.receiver && undone.hand.is_empty());
    }

    #[test]
    fn a_plain_ringed_by_mountains_stays_where_it_is() {
        let mut pipe = WorldPipeline::new();
        let mut params = WorldParams::default();
        params.mesh.subdivision = 6;
        let before = pipe.generate(params.clone());
        let (mesh, h) = (&before.mesh, &before.elevation.elevation_m);
        let within = |i: usize, km: f32| (0..h.len()).filter(move |&j| (mesh.positions[i] - mesh.positions[j]).length() * 6371.0 < km);
        let plain = (0..h.len()).find(|&i| before.lakes.lake_at(i).is_none() && within(i, 900.0).all(|j| (1.0..900.0).contains(&h[j]))).unwrap();
        let (e, n) = mesh.positions[plain].tangent_basis();
        let path = (0..=60).map(|k| {
            let (sin, cos) = (TAU * k as f32 / 60.0).sin_cos();
            let (lat, lon) = (mesh.positions[plain] + (e * cos + n * sin) * (600.0 / 6371.0)).normalize().to_lat_lon();
            [f64::from(lat).to_degrees(), f64::from(lon).to_degrees()]
        }).collect();
        params.edits = vec![Stroke { tool: Tool::Raise, radius_km: 200.0, hardness: 0.6, amount: 3000.0, biome: None, path }];
        let after = pipe.generate(params);
        assert!((after.elevation.elevation_m[plain] - h[plain]).abs() < 1.0, "{} m, then {} m", h[plain], after.elevation.elevation_m[plain]);
    }

    #[test]
    fn a_lake_dug_in_a_plain_does_not_drown_it() {
        let mesh = SphereMesh::generate(5);
        // The plain slopes down to the sea all around, but for a wide flat 2 m too low.
        let flat = |p: Vec3| p.y > 0.8;
        let mut h: Vec<f32> = mesh.positions.iter().map(|&p| if flat(p) { 98.0 } else if p.y > 0.0 { 100.0 * p.y.min(0.8) / 0.8 + 20.0 } else { -3000.0 }).collect();
        let pole = mesh.nearest_cell(Vec3::Y);
        let own: Vec<Touch> = (0..h.len()).map(|i| Touch { dug_m: if i == pole { 200.0 } else { 0.0 }, ..Touch::default() }).collect();
        for i in (0..h.len()).filter(|&i| flat(mesh.positions[i])) {
            h[i] = Flood::new(&mesh, &h).filled()[i] - 2.4;
        }
        h[pole] = 5.0;
        dry_flats(&mesh, &own, &mut h);
        let full = Flood::new(&mesh, &h).filled();
        let wet: Vec<usize> = (0..h.len()).filter(|&i| h[i] > 0.0 && full[i] - h[i] > 2.0).collect();
        assert_eq!(wet, [pole]);
    }

    #[test]
    fn pits_only_let_the_sea_in_where_they_open_on_it() {
        let mesh = SphereMesh::generate(4);
        // A continent over the northern half, dug on its shore & in its middle
        let before: Vec<f32> = mesh.lats.iter().map(|&lat| if lat > 0.0 { 300.0 } else { -3000.0 }).collect();
        let shore = mesh.nearest_cell(Vec3::from_lat_lon(0.03, 0.0));
        let pole = mesh.nearest_cell(Vec3::Y);
        let mut h = before.clone();
        for i in 0..h.len() {
            if (mesh.positions[i] - mesh.positions[shore]).length() < 0.2 || (mesh.positions[i] - mesh.positions[pole]).length() < 0.2 {
                h[i] -= 500.0;
            }
        }
        raise_pits(&mesh, &before, &mut h);
        assert!(h[shore] < 0.0 && h[pole] == PIT_M);
    }

    #[test]
    fn smoothing_evens_out_the_cells_under_the_brush_only() {
        let mesh = SphereMesh::generate(5);
        let uneven: Vec<f32> = (0..mesh.cell_count()).map(|i| 1000.0 + if i % 2 == 0 { 400.0 } else { -400.0 }).collect();
        let own: Vec<Touch> = mesh.positions.iter().map(|p| Touch { smooth: if p.y > 0.7 { 1.0 } else { 0.0 }, ..Touch::default() }).collect();
        let mut h = uneven.clone();
        even_out(&mesh, &own, &mut h);
        let spread = |of: &dyn Fn(usize) -> bool| (0..h.len()).filter(|&i| of(i)).map(|i| (h[i] - 1000.0).abs()).fold(0.0, f32::max);
        assert!(spread(&|i| mesh.positions[i].y > 0.8) < 120.0, "{}", spread(&|i| mesh.positions[i].y > 0.8));
        assert!((0..h.len()).filter(|&i| mesh.positions[i].y <= 0.7).all(|i| h[i] == uneven[i]));
    }
}
