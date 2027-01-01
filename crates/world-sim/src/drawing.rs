//! From a sketch drawn by hand to the start of a world.
//!
//! A sketch only holds broad strokes. Coasts are frayed into gulfs & capes, a stroke of mountains becomes a chain
//! highest along its middle, and islands string out along arcs where some are asked for (see [`archipelago`]). Then
//! come the plates that explain all this. Inland, two of them collide under a chain. Along a coast, the sea floor sinks
//! under the chain, as under the Andes, or under the arc, as under Java: the simulation then finds by itself where the
//! trench & the volcanoes lie. Elsewhere continents ride on their plate in one piece. From there the world is simulated
//! like any other.
//!
//! Distances are in km on a planet of the size of the Earth: a sketch covers the planet, whatever its radius.

use crate::archipelago::Isle;
use crate::refine::{eight, wide_mesh, Finer, BROAD_RAD};
use crate::tectonics::smooth_field;
use crate::volcanism::walk;
use crate::{archipelago, continents, WorldSnapshot};
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::sketch::{Sketch, Zone};
use world_core::{Biome, BoundaryType, SphereMesh, WorldSeed};

pub(crate) const EARTH_KM: f32 = 6371.0;
/// Further than any point of the planet.
const FAR_KM: f32 = 25_000.0;
/// How much harder it is for a plate to grow across a chain or a trench than beside it.
const BARRIER: f32 = 14.0;
/// The same to enter a continent, whose own plate spreads over the sea floor around, and to cross the line where
/// the sea floor sinks. It only happens where no other plate comes.
const WALL: f32 = 400.0;
/// An ocean this close to the middle of a chain sinks under it, or up to the second distance if there is none nearly
/// as close on the other side.
const COASTAL_KM: (f32, f32) = (350.0, 1100.0);
/// Longest way from that coast to a trench drawn off it, and from the coast to where the sea floor sinks because of it:
/// any further, volcanoes would stand in the sea.
const OFFSHORE_KM: (f32, f32) = (1000.0, 260.0);
/// Width of the shelf above a sea floor that sinks.
const FOREARC_KM: f32 = 75.0;
/// Way from the crest of an arc of islands to its trench, and to the sea behind it: volcanoes stand 120 to 340 km away
/// from the trench.
const ARC_KM: (f32, f32) = (170.0, 110.0);
/// Speed at which plates meet under what was drawn, on the scale of Euler poles.
const PUSH: f32 = 1.05;
const MAX_PLATES: usize = 32;
/// Depth of a shoal for its distance to the coast (m per km).
const SHOAL_SLOPE: f32 = 1.2;
const NO_FRONT: u32 = u32::MAX;
const MASSIF_KM2: f32 = 150_000.0;
/// Waters smaller than this share of the planet are no ocean.
const LAKE: f32 = 0.03;
/// Half of the width from which waters are an ocean.
const WIDE_KM: f32 = 300.0;
/// Continents smaller than this share of the planet hold in one plate, unless mountains were drawn inside.
const WHOLE: f32 = 0.25;

/// Where the noises that bend strokes are read, along each axis, and how far those of chains of mountains stray.
const BENDS: [Vec3; 3] = [Vec3::new(1.7, 8.2, 3.3), Vec3::new(6.1, 2.4, 9.6), Vec3::new(4.9, 5.8, 0.7)];
const FOLDS_KM: f32 = 480.0;

/// How a sketch is read: strokes waver, coasts are frayed.
struct Hand<'a> {
    sketch: &'a Sketch,
    warp: Noise3D,
    fray: Noise3D,
    folds: Noise3D,
    bend_km: f32,
    gulfs_km: f32,
    bays_km: f32,
    /// How much wider an island may get, in share of its width
    growth: f32,
}

impl<'a> Hand<'a> {
    /// `fine` if the world is for cells of 10 km, which show small islands & bays; the others stay as they always were.
    fn new(seed: WorldSeed, sketch: &'a Sketch, fine: bool) -> Self {
        // The noises below stay within about 0.15 of 0 two times out of three.
        let loose = sketch.freedom.powf(0.8);
        Self {
            sketch,
            warp: Noise3D::new(seed.stage_u64("drawing_warp")),
            fray: Noise3D::new(seed.stage_u64("drawing_fray")),
            folds: Noise3D::new(seed.stage_u64("drawing_folds")),
            bend_km: lerp(160.0, 900.0, loose),
            gulfs_km: lerp(if fine { 60.0 } else { 120.0 }, 1500.0, loose),
            bays_km: lerp(if fine { 160.0 } else { 300.0 }, 1100.0, loose),
            growth: if fine { 0.35 } else { f32::MAX },
        }
    }

    /// Where a point is on the sketch.
    fn bent(&self, p: Vec3) -> Vec3 {
        p + Self::shift(&self.warp, p, 4, 4.5, self.bend_km)
    }

    fn shift(noise: &Noise3D, p: Vec3, octaves: u32, frequency: f32, km: f32) -> Vec3 {
        let [x, y, z] = noise.fbm_bands(BENDS.map(|o| (p + o, octaves, frequency, 2.1, 0.5)), f32::INFINITY);
        Vec3::new(x, y, z) * (km / EARTH_KM)
    }

    /// Zone of a point. Strokes waver a little, chains of mountains more than the others.
    fn zone(&self, p: Vec3) -> Zone {
        let q = self.bent(p);
        match self.sketch.zone_at(q.normalize()) {
            Zone::Land | Zone::Mountains => match self.sketch.zone_at((q + Self::shift(&self.folds, p, 3, 11.0, FOLDS_KM)).normalize()) {
                Zone::Mountains => Zone::Mountains,
                _ => Zone::Land,
            },
            other => other,
        }
    }

    /// Zone of each cell of the finest mesh. In the middle of a sea, that of one point is enough for all those around.
    fn fine_zones(&self, finer: &Finer) -> Vec<Zone> {
        /// Steepest slope of the noise, a little over what the gradients of its lattice make of it at most: 3.75
        const STEEPEST: f32 = 4.0;
        let bend = 3.0f32.sqrt() * self.bend_km / EARTH_KM;
        let waves = 4.5 * (1.0 + 1.05 + 1.05 * 1.05 + 1.05 * 1.05 * 1.05) / 1.875; // see `bent`
        let reach = 1.1 * finer.far * (1.0 + STEEPEST * bend * waves) / (1.0 - bend);
        let alone = |&p: &Vec3| self.sketch.zone_around(self.bent(p).normalize(), reach).filter(|zone| !matches!(zone, Zone::Land | Zone::Mountains));
        let alone: Vec<Option<Zone>> = wide_mesh().positions.par_iter().map(alone).collect();
        let (mut zones, positions) = (vec![Zone::Sea; finer.near.len()], &finer.mesh.positions);
        // As `zone`, eight cells at a time
        const LOT: usize = 4096;
        zones.par_chunks_mut(LOT).enumerate().for_each(|(lot, zones)| {
            let first = lot * LOT;
            let mut left: Vec<(usize, Vec3)> = Vec::new();
            for (k, zone) in zones.iter_mut().enumerate() {
                match alone[finer.near[first + k] as usize] {
                    Some(own) => *zone = own,
                    None => left.push((k, positions[first + k])),
                }
            }
            let shift = |noise, octaves, frequency, km: f32, left: &mut Vec<(usize, Vec3)>| {
                let mut bend = Noise3D::trio(noise, BENDS, octaves, frequency, 2.1, 0.5, f32::INFINITY);
                for cells in left.chunks_mut(8) {
                    let [x, y, z] = bend(&eight(|k| positions[first + cells[k.min(cells.len() - 1)].0]));
                    for (k, (_, q)) in cells.iter_mut().enumerate() {
                        *q = *q + Vec3::new(x[k], y[k], z[k]) * (km / EARTH_KM);
                    }
                }
            };
            shift(&self.warp, 4, 4.5, self.bend_km, &mut left);
            left.retain(|&(k, q)| {
                zones[k] = self.sketch.zone_at(q.normalize());
                matches!(zones[k], Zone::Land | Zone::Mountains)
            });
            shift(&self.folds, 3, 11.0, FOLDS_KM, &mut left);
            for (k, q) in left {
                zones[k] = if self.sketch.zone_at(q.normalize()) == Zone::Mountains { Zone::Mountains } else { Zone::Land };
            }
        });
        zones
    }

    /// Which cells of a mesh are land, given the strokes of land & of water: gulfs, bays & capes, and islands off the
    /// coast. The coast stays far from the middle of an isthmus or of a strait, or it would often cut the one & close
    /// the other.
    fn land(&self, mesh: &SphereMesh, ground: &Stroke, water: &Stroke) -> Vec<bool> {
        let fray = &self.fray;
        let room_km = |s: &Stroke, i: usize| (0.45 * s.half_km(i) - 0.3 * mesh.avg_edge_rad * EARTH_KM).max(0.0);
        (0..mesh.cell_count())
            .into_par_iter()
            .map(|i| {
                let p = mesh.positions[i];
                let [gulfs, bays] = fray.fbm_bands([(p + Vec3::new(7.7, 3.1, 5.9), 3, 4.6, 2.05, 0.5), (p, 4, 12.0, 2.05, 0.56)], f32::INFINITY);
                let moved = self.gulfs_km * gulfs + self.bays_km * bays;
                // Nor does an island grow out of proportion: at sea, both distances tell how wide the closest land is.
                let wide_km = ground.axis_km[i] - ground.inner_km[i].abs();
                ground.inner_km[i] + moved.clamp(-room_km(ground, i), room_km(water, i).min(self.growth * wide_km.max(0.0))) > 0.0
            })
            .collect()
    }
}

/// What a sketch asks of each cell.
pub struct Drawing {
    /// Distance to the coast, positive on land.
    pub shore_km: Vec<f32>,
    /// Continental crust: the land and its shelves.
    pub crust: Vec<bool>,
    /// Height of the chains of mountains, from 0 to about 1 on the main massifs.
    pub chain: Vec<f32>,
    /// Distance to the middle of the closest chain or arc of islands.
    pub axis_km: Vec<f32>,
    /// Chains & trenches along the middle of which two plates meet, in patches, the largest first.
    belts: Vec<Vec<usize>>,
    /// Inside one of them.
    in_belt: Vec<bool>,
    /// Chains under which the sea floor sinks.
    fronts: Vec<Front>,
    /// On both sides of the edge of the crust where it does: number of the front, `NO_FRONT` elsewhere.
    sinking: Vec<u32>,
}

/// A chain of mountains that runs along an ocean.
struct Front {
    /// Cells of the ocean closest to the chain, all along it, each with the point of the chain it was seen from.
    coast: Vec<(usize, usize)>,
    /// A cell in the middle of the chain, and the direction of the ocean there.
    middle: usize,
    seaward: Vec3,
}

impl Drawing {
    /// `fine`: see `Hand::new`.
    pub fn read(mesh: &SphereMesh, seed: WorldSeed, sketch: &Sketch, fine: bool) -> Self {
        let n = mesh.cell_count();
        let hand = Hand::new(seed, sketch, fine);
        let (fray, folds) = (&hand.fray, &hand.folds);
        let zones: Vec<Zone> = mesh.positions.par_iter().map(|&p| hand.zone(p)).collect();
        let drawn = |i: usize| matches!(zones[i], Zone::Land | Zone::Mountains);
        let painted_as = |zone: Zone| Stroke::of(mesh, |i| zones[i] == zone);
        let ((ground, water), (range, gash)) = rayon::join(|| Stroke::both(mesh, drawn), || rayon::join(|| painted_as(Zone::Mountains), || painted_as(Zone::Trench)));
        let mut land = hand.land(mesh, &ground, &water);
        let archipelago = |i: usize| zones[i] == Zone::Islands;
        let painted = patches(mesh, archipelago);
        let (arcs, isle_km) = if fine {
            let (isles, arcs) = archipelago::plan(mesh, seed, &painted, &ground.inner_km);
            // Those that such wide cells hold
            let of = archipelago::isle_of(mesh, seed, &isles, 10.0, |i| !land[i]);
            land.iter_mut().zip(&of).for_each(|(land, &of)| *land |= of != archipelago::NO_ISLE);
            (arcs, archipelago::isle_km(mesh, &isles))
        } else {
            (archipelago::lay(mesh, seed, &painted, &ground.inner_km, &mut land), vec![-FAR_KM; n])
        };
        let crests: Vec<(usize, Vec3)> = arcs.iter().flatten().copied().collect();
        let shores: Vec<(usize, f32)> = (0..n).filter(|&i| land[i] && mesh.neighbors_of(i).iter().any(|&nb| !land[nb as usize])).map(|i| (i, 0.0)).collect();
        let (mut shore_km, ((arc_km, crest_of), (_, shore_of))) = rayon::join(
            || signed_km(mesh, |i| land[i]),
            || rayon::join(
                || spread(mesh, &crests.iter().map(|&(i, _)| (i, 0.0)).collect::<Vec<_>>(), |_, _| 1.0),
                || spread(mesh, &shores, |_, _| 1.0),
            ),
        );

        // Channels & narrow seas are no ocean either.
        let wide: Vec<(usize, f32)> = (0..n).filter(|&i| shore_km[i] < -WIDE_KM).map(|i| (i, 0.0)).collect();
        let (wide_km, _) = spread(mesh, &wide, |_, _| 1.0);
        let mut open: Vec<bool> = (0..n).map(|i| !land[i] && wide_km[i] < 1.4 * WIDE_KM).collect();
        for i in continents::small_patches(mesh, |i| land[i] as u16, LAKE) {
            open[i] = false;
        }
        // Chains that no ocean borders are the work of a collision.
        let (mut belts, mut fronts) = (Vec::new(), Vec::new());
        let cell_km2 = (mesh.avg_edge_rad * EARTH_KM).powi(2) * 0.87;
        for patch in patches(mesh, |i| zones[i] == Zone::Mountains) {
            // Lone massifs move no plate.
            if (patch.len() as f32) * cell_km2 < MASSIF_KM2 {
                continue;
            }
            match Front::of(mesh, &range, &patch, &open) {
                Some(front) => fronts.push(front),
                None => belts.push(patch),
            }
        }
        // The sea floor sinks under arcs too.
        fronts.extend(arcs.iter().filter_map(|arc| Front::of_arc(mesh, arc, &open)));
        let coast: Vec<(usize, usize, u32)> = (0..).zip(&fronts).flat_map(|(k, f)| f.coast.iter().map(move |&(i, axis)| (i, axis, k))).collect();
        let (front_km, coast_of) = spread(mesh, &coast.iter().map(|&(i, ..)| (i, 0.0)).collect::<Vec<_>>(), |_, _| 1.0);
        // On the same side of the chain as the ocean that sinks
        let seaward = |i: usize| {
            coast.get(coast_of[i] as usize).is_some_and(|&(c, axis, _)| {
                let from = mesh.positions[axis];
                (mesh.positions[i] - from).dot(mesh.positions[c] - from) > 0.0
            })
        };
        // A trench drawn off such a coast is the one where the sea floor sinks.
        let mut bottom: Vec<(usize, f32)> = Vec::new();
        for patch in patches(mesh, |i| zones[i] == Zone::Trench) {
            if 2 * patch.iter().filter(|&&i| front_km[i] < OFFSHORE_KM.0).count() > patch.len() {
                bottom.extend(patch.iter().filter(|&&i| gash.axis_km[i] == 0.0).map(|&i| (i, 0.0)));
            } else {
                belts.push(patch);
            }
        }
        let (bottom_km, bottom_of) = spread(mesh, &bottom, |_, _| 1.0);

        // Seas are shallow around the islands of an archipelago, and over the margins of continents. Where the sea
        // floor sinks, the margin is narrow. The islands of an arc stand on the same ridge.
        let shelf: Vec<f32> = mesh.positions.par_iter().map(|&p| fray.fbm(p + Vec3::new(3.8, 7.1, 1.2), 3, 3.4, 2.0, 0.5)).collect();
        let shallow = |i: usize| {
            let beyond = crests.get(crest_of[i] as usize).is_some_and(|&(c, out)| (mesh.positions[i] - mesh.positions[c]).dot(out) > 0.0);
            let ridge = arc_km[i] < if beyond && seaward(i) { ARC_KM.0 } else { ARC_KM.1 };
            land[i] || ridge || isle_km[i] > -60.0 - 250.0 * shelf[i].max(0.0) || (archipelago(i) && !(beyond && seaward(i)) && shore_km[i] > -110.0 - 500.0 * shelf[i])
        };
        let count = |f: &dyn Fn(usize) -> bool| (0..n).filter(|&i| f(i)).count() as f32 / n as f32;
        let share = continents::crust_share(count(&|i| land[i])) + count(&|i| shallow(i)) - count(&|i| land[i]);
        let margin_km = |i: usize| {
            if !seaward(i) {
                FAR_KM
            } else if bottom_km[i] < OFFSHORE_KM.0 {
                (-shore_km[bottom[bottom_of[i] as usize].0]).clamp(FOREARC_KM, OFFSHORE_KM.1)
            } else {
                // It widens again further along the coast.
                let along_km = shores.get(shore_of[i] as usize).map_or(FAR_KM, |s| front_km[s.0]);
                FOREARC_KM + 3.0 * (along_km - 400.0).max(0.0)
            }
        };
        let depth: Vec<f32> = (0..n)
            .map(|i| {
                if shallow(i) {
                    FAR_KM
                } else if -shore_km[i] > margin_km(i) {
                    -FAR_KM
                } else if seaward(i) && bottom_km[i] < OFFSHORE_KM.0 {
                    FAR_KM
                } else if zones[i] == Zone::Trench {
                    -FAR_KM
                } else {
                    shore_km[i] + 260.0 * shelf[i]
                }
            })
            .collect();
        let edge = *depth.clone().select_nth_unstable_by(((share * n as f32) as usize).min(n - 1), |a, b| b.total_cmp(a)).1;
        let mut crust: Vec<bool> = depth.iter().map(|&d| d > edge.max(-1500.0)).collect();
        // No scraps of ocean floor inside continents.
        for i in continents::small_patches(mesh, |i| crust[i] as u16, continents::POCKET) {
            crust[i] = true;
        }
        let edge_of = |i: usize| mesh.neighbors_of(i).iter().any(|&nb| crust[nb as usize] != crust[i]);
        let sinking = (0..n)
            .map(|i| {
                let near = front_km[i] < 350.0 || (bottom_km[i] < OFFSHORE_KM.0 && front_km[i] < OFFSHORE_KM.1 + 200.0);
                if near && seaward(i) && edge_of(i) { coast[coast_of[i] as usize].2 } else { NO_FRONT }
            })
            .collect();

        // A chain is no wall: it widens into massifs, sinks into passes, and dies out in foothills.
        let mut chain: Vec<f32> = (0..n)
            .into_par_iter()
            .map(|i| {
                if shore_km[i] < 0.0 || (range.inner_km[i] < -500.0 && !archipelago(i)) {
                    return 0.0;
                }
                let p = mesh.positions[i];
                let massif = folds.fbm(p + Vec3::new(5.2, 8.1, 2.4), 3, 7.0, 2.0, 0.5);
                let ridge = folds.ridged(p + Vec3::new(0.0, 1.7, 3.1), 4, 9.5, 2.05, 0.54);
                let hills = 0.34 * (range.inner_km[i].min(0.0) / 170.0).exp() * smoothstep(0.35, 0.95, ridge + 0.8 * massif);
                let height = 1.0 - smoothstep(0.05, 1.0, range.axis_km[i] / (range.half_km(i) * (1.0 + 2.2 * massif).clamp(0.45, 1.5)));
                // Volcanoes of an arc, and the rugged heights of the other islands
                let (least, on_arc) = if fine { (0.45, 0.45) } else { (0.16, 0.40) };
                let isle = if archipelago(i) { least + on_arc * (-(arc_km[i] / 130.0).powi(2)).exp() } else { 0.0 };
                height.max(hills).max(isle) * (0.55 + 1.7 * massif + 0.55 * ridge).clamp(0.22, 1.12)
            })
            .collect();
        smooth_field(mesh, &mut chain, 1);

        archipelago::sow_shoals(mesh, seed, &painted, &crust, &arc_km, &mut shore_km);
        let axis_km = range.axis_km.iter().zip(&arc_km).map(|(a, b)| a.min(*b)).collect();

        belts.retain(|b| b.len() >= 4);
        belts.sort_by_key(|b| Reverse(b.len()));
        let mut in_belt = vec![false; n];
        for &i in belts.iter().flatten() {
            in_belt[i] = true;
        }
        Self { shore_km, crust, chain, axis_km, belts, in_belt, fronts, sinking }
    }

    /// Plate of each cell, and how many there are: about `wanted`, more if the drawing takes more.
    pub fn plates(&self, mesh: &SphereMesh, seed: WorldSeed, wanted: usize) -> (Vec<u16>, usize) {
        let mut rng = seed.stage("drawing_plates");
        let km = |a: Vec3, b: Vec3| (a - b).length() * EARTH_KM;
        let mut centers: Vec<usize> = Vec::new();
        let add = |centers: &mut Vec<usize>, at: Vec3, apart_km: f32| {
            let i = mesh.nearest_cell(at);
            if centers.len() < MAX_PLATES && !self.in_belt[i] && centers.iter().all(|&c| km(mesh.positions[c], mesh.positions[i]) > apart_km) {
                centers.push(i);
            }
        };

        // One plate on each side of a chain.
        for belt in &self.belts {
            let sum = belt.iter().fold(Vec3::ZERO, |s, &i| s + mesh.positions[i]);
            let middle = sum.normalize();
            let near = |i: usize| km(mesh.positions[i], middle);
            let at = belt.iter().copied().min_by(|&a, &b| near(a).total_cmp(&near(b))).map_or(middle, |i| mesh.positions[i]);
            let (east, north) = at.tangent_basis();
            let (mut xx, mut xy, mut yy) = (0.0f32, 0.0f32, 0.0f32);
            for &i in belt.iter().filter(|&&i| km(mesh.positions[i], at) < 1800.0) {
                let d = mesh.positions[i] - at;
                let (x, y) = (d.dot(east), d.dot(north));
                (xx, xy, yy) = (xx + x * x, xy + x * y, yy + y * y);
            }
            let along = 0.5 * (2.0 * xy).atan2(xx - yy);
            let across = north * along.cos() - east * along.sin();
            for side in [across, -across] {
                // Out of the stroke first, however wide.
                let step = 150.0 / EARTH_KM;
                let out = (1..20).map(|k| k as f32 * step).find(|&a| !self.in_belt[mesh.nearest_cell(at * a.cos() + side * a.sin())]);
                if let Some(a) = out {
                    let a = a + 750.0 / EARTH_KM;
                    add(&mut centers, at * a.cos() + side * a.sin(), 450.0);
                }
            }
        }
        // One under each continent, and one that sinks along each coast lined with mountains.
        let continents = patches(mesh, |i| self.crust[i]);
        let mut continent_of = vec![usize::MAX; mesh.cell_count()];
        for (k, c) in continents.iter().enumerate() {
            c.iter().for_each(|&i| continent_of[i] = k);
        }
        let borne = |centers: &[usize], k: usize| centers.iter().any(|&c| continent_of[c] == k);
        // Plate that sinks under each front
        let mut sinks = vec![usize::MAX; self.fronts.len()];
        for (f, sinks) in self.fronts.iter().zip(&mut sinks) {
            if !borne(&centers, continent_of[f.middle]) && centers.len() < MAX_PLATES {
                centers.push(f.middle);
            }
            // In the middle of the ocean if it is narrow.
            let at = mesh.positions[f.middle];
            let off = |far_km: f32| mesh.nearest_cell(at * (far_km / EARTH_KM).cos() + f.seaward * (far_km / EARTH_KM).sin());
            let floor: Vec<usize> = (1..50).map(|k| off(50.0 * k as f32)).skip_while(|&i| self.crust[i]).take_while(|&i| !self.crust[i]).collect();
            if let Some(&i) = floor.get((floor.len() / 2).min(18)) {
                let close = centers.iter().position(|&c| !self.crust[c] && km(mesh.positions[c], mesh.positions[i]) < 450.0);
                if close.is_none() && centers.len() < MAX_PLATES {
                    centers.push(i);
                }
                *sinks = close.unwrap_or(centers.len() - 1);
            }
        }
        for (k, c) in continents.iter().enumerate() {
            if c.len() * 150 > mesh.cell_count() && centers.len() < MAX_PLATES / 2 && !borne(&centers, k) {
                centers.extend(c.iter().copied().max_by(|&a, &b| self.shore_km[a].total_cmp(&self.shore_km[b])));
            }
        }
        // The others fill the largest gaps left, more or less.
        for _ in 0..20 * MAX_PLATES {
            if centers.len() >= wanted.clamp(4, MAX_PLATES) {
                break;
            }
            let gap = |p: Vec3| centers.iter().map(|&c| km(mesh.positions[c], p)).fold(f32::INFINITY, f32::min);
            let tries: [Vec3; 5] = std::array::from_fn(|_| rng.unit_sphere());
            let best = tries.into_iter().max_by(|&a, &b| gap(a).total_cmp(&gap(b))).unwrap();
            let k = continent_of[mesh.nearest_cell(best)];
            if k == usize::MAX || !borne(&centers, k) || continents[k].len() as f32 > WHOLE * mesh.cell_count() as f32 {
                add(&mut centers, best, 0.0);
            }
        }
        if centers.is_empty() {
            // Mountains everywhere
            centers.push(0);
        }

        // They grow until they meet: easily across a continent, hardly across what was drawn as a boundary.
        let ease = Noise3D::new(seed.stage_u64("drawing_ease"));
        let toll: Vec<f32> = (0..mesh.cell_count())
            .into_par_iter()
            .map(|i| {
                let rough = (1.6 * ease.fbm(mesh.positions[i], 4, 3.0, 2.1, 0.55)).exp();
                rough * if self.in_belt[i] { BARRIER } else { 1.0 } * if self.crust[i] { 0.6 } else { 1.0 }
            })
            .collect();
        let mut start: Vec<(usize, f32)> = centers.iter().map(|&c| (c, rng.range_f32(0.0, 900.0))).collect();
        let mut plate: Vec<usize> = (0..centers.len()).collect();
        // The plate that sinks reaches the coast all along it.
        for i in (0..self.sinking.len()).filter(|&i| self.sinking[i] != NO_FRONT && !self.crust[i]) {
            let k = sinks[self.sinking[i] as usize];
            if k != usize::MAX && !centers.contains(&i) {
                start.push((i, 0.0));
                plate.push(k);
            }
        }
        let (_, from) = spread(mesh, &start, |i, j| {
            let edge = if self.sinks(i, j) || (self.crust[j] && !self.crust[i]) { WALL } else { 0.0 };
            0.5 * (toll[i] + toll[j]) + edge
        });
        (from.iter().map(|&k| plate[k as usize] as u16).collect(), centers.len())
    }

    /// Whether the sea floor sinks between two neighbors.
    fn sinks(&self, i: usize, j: usize) -> bool {
        self.crust[i] != self.crust[j] && self.sinking[i] != NO_FRONT && self.sinking[j] != NO_FRONT
    }

    /// Changes the motion of plates, given by their Euler poles, so that they push against each other under the
    /// drawn chains & trenches. Elsewhere they move as they like.
    pub fn push_plates(&self, mesh: &SphereMesh, plate_id: &[u16], poles: &mut [Vec3]) {
        // How the speed across & along each stretch of boundary depends on the difference of two poles.
        let mut borders: BTreeMap<(u16, u16), Vec<(Vec3, Vec3)>> = BTreeMap::new();
        for i in 0..plate_id.len() {
            for &nb in mesh.neighbors_of(i) {
                let j = nb as usize;
                if plate_id[i] >= plate_id[j] {
                    continue;
                }
                if self.in_belt[i] || self.in_belt[j] || self.sinks(i, j) {
                    let to = (mesh.positions[j] - mesh.positions[i]).normalize();
                    let middle = (mesh.positions[i] + mesh.positions[j]).normalize();
                    borders.entry((plate_id[i], plate_id[j])).or_default().push((middle.cross(to), to));
                }
            }
        }

        // Least squares, kept close to the motions given.
        let size = 3 * poles.len();
        const HOLD: f64 = 0.04;
        let mut m = vec![vec![0.0f64; size + 1]; size];
        for (k, row) in m.iter_mut().enumerate() {
            let pole = poles[k / 3];
            row[k] = HOLD;
            row[size] = HOLD * f64::from([pole.x, pole.y, pole.z][k % 3]);
        }
        let mut ask = |(p, q): (u16, u16), a: Vec3, speed: f32, weight: f64| {
            let a = [a.x, a.y, a.z].map(f64::from);
            for (from, sign) in [(p, 1.0), (q, -1.0)] {
                for r in 0..3 {
                    let row = &mut m[3 * from as usize + r];
                    for c in 0..3 {
                        row[3 * p as usize + c] += weight * sign * a[r] * a[c];
                        row[3 * q as usize + c] -= weight * sign * a[r] * a[c];
                    }
                    row[size] += weight * sign * a[r] * f64::from(speed);
                }
            }
        };
        for (&(p, q), stretches) in &borders {
            // A few cells of contact say little.
            let weight = (stretches.len() as f64 / 12.0).min(1.0) / stretches.len() as f64;
            for &(across, along) in stretches {
                ask((p, q), across, PUSH, weight);
                ask((p, q), along, 0.0, 0.25 * weight);
            }
        }
        let solved = solve(m);
        for (pole, v) in poles.iter_mut().zip(solved.chunks_exact(3)) {
            *pole = Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32);
        }
        let fastest = poles.iter().map(|p| p.length()).fold(0.0, f32::max);
        if fastest > 1.8 {
            poles.iter_mut().for_each(|p| *p = *p * (1.8 / fastest));
        }
    }
}

/// Islands of the archipelagos of a sketch, for a world on cells of 10 km. `mesh` is that of its plates.
pub fn isles(mesh: &SphereMesh, seed: WorldSeed, sketch: &Sketch) -> Vec<Isle> {
    let hand = Hand::new(seed, sketch, true);
    let zones: Vec<Zone> = mesh.positions.par_iter().map(|&p| hand.zone(p)).collect();
    let painted = patches(mesh, |i| zones[i] == Zone::Islands);
    if painted.is_empty() {
        return Vec::new();
    }
    let ground = Stroke::of(mesh, |i| matches!(zones[i], Zone::Land | Zone::Mountains));
    archipelago::plan(mesh, seed, &painted, &ground.inner_km).0
}

/// Zone of each cell of the finest mesh.
pub fn fine_zones(finer: &Finer, seed: WorldSeed, sketch: &Sketch) -> Vec<Zone> {
    Hand::new(seed, sketch, true).fine_zones(finer)
}

/// `Drawing::shore_km` on the finest mesh, whose `zones` are known, as precise as the sketch, and the island of each cell, see `archipelago::isle_of`.
pub fn fine_shore(mesh: &SphereMesh, seed: WorldSeed, sketch: &Sketch, zones: Vec<Zone>, isles: &[Isle]) -> (Vec<f32>, Vec<u32>) {
    let hand = Hand::new(seed, sketch, true);
    let drawn = |i: usize| matches!(zones[i], Zone::Land | Zone::Mountains);
    let (ground, water) = Stroke::both(mesh, drawn);
    let mut land = hand.land(mesh, &ground, &water);
    let of = archipelago::isle_of(mesh, seed, isles, 0.0, |i| !land[i] && ground.inner_km[i] < -20.0);
    land.iter_mut().zip(&of).for_each(|(land, &of)| *land |= of != archipelago::NO_ISLE);
    (signed_km(mesh, |i| land[i]), of)
}

/// Keeps land & sea where they were drawn, whatever the relief makes of them: low hills & plains rise out of the
/// sea, and shelves sink under it. Shoals stand right below its surface: noise brings islets out of them.
///
/// `held_km` is the distance to the coast that this relief already keeps to, on wider cells; empty if there is none.
pub fn hold_coast(mesh: &SphereMesh, hills: &Noise3D, shore_km: &[f32], held_km: &[f32], volcano_m: &[f32], elevation_m: &mut [f32]) {
    // Smooth maximum of a height & of the least one allowed
    let above = |v: f32, least: f32, soft: f32| {
        let x = (v - least) / soft;
        least + soft * if x > 20.0 { x } else { x.exp().ln_1p() }
    };
    let lower = |d: f32| lerp(0.45, 1.0, smoothstep(0.0, 200.0, d));
    // The relief was made softer already.
    let soft = if held_km.is_empty() { 1.0 } else { 0.3 };
    elevation_m.par_iter_mut().enumerate().for_each(|(i, h)| {
        let d = shore_km[i];
        if d > 0.0 {
            let hill = hills.ridged(mesh.positions[i] + Vec3::new(2.9, 4.4, 8.7), 4, 9.0, 2.1, 0.5);
            // Hills on islands & along the coast; inland, a slope that leads rivers to the sea.
            let least = 8.0 + 0.2 * d.min(1500.0) + 330.0 * hill * hill * (1.0 - (-d / 170.0).exp()) * (1.0 - smoothstep(150.0, 500.0, d));
            *h = above(*h * lower(d) / held_km.get(i).map_or(1.0, |&d| lower(d)), least, 45.0 * soft);
        } else if d < 0.0 && volcano_m[i] < 300.0 {
            let least = 15.0 + 110.0 * (1.0 - (d / 140.0).exp());
            *h = -above(-*h, least, 30.0 * soft);
            if d > -archipelago::SHOAL_KM {
                *h = h.max(SHOAL_SLOPE * d);
            }
        }
    });
}

/// Sketch of an existing world, to start a drawing from, with the biomes that were painted for it.
pub fn trace(world: &WorldSnapshot, width: usize, height: usize) -> Sketch {
    let (mesh, tec, h) = (&world.mesh, &world.tectonics, &world.elevation.elevation_m);
    // Coasts are as precise as cells are, but a chain is one stroke, valleys included.
    let mut broad = h.clone();
    if mesh.avg_edge_rad < BROAD_RAD {
        smooth_field(mesh, &mut broad, 9);
    }
    // Broad strokes: what a cell shows must hold around it too.
    let mostly = |i: usize, f: &dyn Fn(usize) -> bool| {
        let around = mesh.neighbors_of(i);
        2 * (around.iter().filter(|&&nb| f(nb as usize)).count() + f(i) as usize) > around.len() + 1
    };
    let zones: Vec<Zone> = (0..mesh.cell_count())
        .map(|i| {
            let high = |i: usize| broad[i] > 1200.0 && tec.orogeny_lift_m[i] + 0.72 * tec.paleo_relief_m[i] > 1700.0;
            let sinking = |i: usize| broad[i] < -5200.0 && matches!(tec.boundary_type[i], BoundaryType::SubductionOceanic | BoundaryType::SubductionContinental);
            if h[i] > 0.0 {
                if mostly(i, &high) { Zone::Mountains } else { Zone::Land }
            } else if mostly(i, &sinking) {
                Zone::Trench
            } else {
                Zone::Sea
            }
        })
        .collect();
    let hint = std::cell::Cell::new(0);
    let sketch = Sketch::draw(width, height, 0.0, |dir| {
        hint.set(mesh.nearest_cell_from(dir, hint.get()));
        zones[hint.get()]
    });
    match &world.params.sketch {
        Some(drawn) if drawn.biomes().is_some() => sketch.painted(|dir| drawn.biome_at(dir).checked_sub(1).map(|k| Biome::PAINTED[k])),
        _ => sketch,
    }
}

impl Front {
    /// The ocean `open` that borders a chain on one side, if it does along most of it: looks for it around the way
    /// straight across the chain.
    fn of(mesh: &SphereMesh, range: &Stroke, chain: &[usize], open: &[bool]) -> Option<Self> {
        let axis: Vec<usize> = chain.iter().copied().filter(|&i| range.axis_km[i] == 0.0).collect();
        // Not a lone massif, nor half of a continent
        if axis.len() < 4 || axis.len() > 4000 || 8 * chain.len() > open.len() {
            return None;
        }
        let at = |k: usize| mesh.positions[axis[k]];
        let around = |k: usize, far_km: f32| (0..axis.len()).filter(move |&o| (at(o) - at(k)).length() * EARTH_KM < far_km);

        // Direction of the chain at each point, turned the same way from one to the next
        const SPAN_KM: f32 = 650.0;
        let mut along: Vec<Vec3> = (0..axis.len())
            .map(|k| {
                let (east, north) = at(k).tangent_basis();
                let (mut xx, mut xy, mut yy) = (0.0f32, 0.0f32, 0.0f32);
                for o in around(k, SPAN_KM) {
                    let d = at(o) - at(k);
                    let (x, y) = (d.dot(east), d.dot(north));
                    (xx, xy, yy) = (xx + x * x, xy + x * y, yy + y * y);
                }
                let turn = 0.5 * (2.0 * xy).atan2(xx - yy);
                east * turn.cos() + north * turn.sin()
            })
            .collect();
        let mean = axis.iter().fold(Vec3::ZERO, |s, &i| s + mesh.positions[i]) * (1.0 / axis.len() as f32);
        let from_mean = |k: &usize| (at(*k) - mean).length();
        let mut order: Vec<usize> = (0..axis.len()).collect();
        order.sort_by(|a, b| from_mean(a).total_cmp(&from_mean(b)));
        // From the middle outwards, always to the point whose direction is the closest to one already turned.
        let mut link = vec![(f32::NEG_INFINITY, false); axis.len()];
        let mut left: Vec<usize> = order.clone();
        while !left.is_empty() {
            let next = (0..left.len()).max_by(|&a, &b| link[left[a]].0.total_cmp(&link[left[b]].0).then(b.cmp(&a))).unwrap();
            let k = left.remove(next);
            if link[k].1 {
                along[k] = -along[k];
            }
            for &o in &left {
                let km = (at(o) - at(k)).length() * EARTH_KM;
                let same = along[o].dot(along[k]);
                let sure = same.abs() - 0.5 * km / SPAN_KM;
                if km < SPAN_KM && sure > link[o].0 {
                    link[o] = (sure, same < 0.0);
                }
            }
        }

        // The closest ocean on each side
        let step_km = 0.4 * mesh.avg_edge_rad * EARTH_KM;
        let look = |k: usize, side: f32| {
            let across = along[k].cross(at(k)) * side;
            let ray = |turn: f32| {
                let (way, mut near) = (across * turn.cos() + along[k] * turn.sin(), axis[k]);
                (1..=(2.0 * COASTAL_KM.1 / step_km) as usize).map(|s| s as f32 * step_km).find_map(|km| {
                    let a = km / EARTH_KM;
                    near = mesh.nearest_cell_from(at(k) * a.cos() + way * a.sin(), near);
                    open[near].then_some((km, near))
                })
            };
            [0.0f32, 0.5, -0.5].into_iter().filter_map(ray).min_by(|a, b| a.0.total_cmp(&b.0))
        };
        let seen: Vec<[Option<(f32, usize)>; 2]> = (0..axis.len()).map(|k| [look(k, 1.0), look(k, -1.0)]).collect();
        let border = |way: usize| {
            let side = 1.0 - 2.0 * way as f32;
            let (mut coast, mut score) = (Vec::new(), 0.0f32);
            for (ways, &from) in seen.iter().zip(&axis) {
                let Some((km, cell)) = ways[way] else { continue };
                let other_km = ways[1 - way].map_or(FAR_KM, |(km, _)| km);
                if km < COASTAL_KM.0 || (km < COASTAL_KM.1 && km < 0.6 * other_km) {
                    coast.push((cell, from));
                    score += 1.0 - 0.5 * km / COASTAL_KM.1;
                }
            }
            // Between two oceans, arcs bulge towards the one that sinks.
            let core = &order[..axis.len().div_ceil(2)];
            let bulge = core.iter().map(|&k| (at(k) - mean).dot(along[k].cross(at(k)) * side)).sum::<f32>() / core.len() as f32;
            let length = from_mean(&order[axis.len() - 1]).max(1e-6);
            (score * (1.0 + (2.0 * bulge / length).clamp(-0.2, 0.2)), coast, side)
        };
        let (left, right) = (border(0), border(1));
        let (_, coast, side) = if left.0 >= right.0 { left } else { right };
        let middle = order[0];
        (2 * coast.len() > axis.len()).then(|| Self { coast, middle: axis[middle], seaward: along[middle].cross(at(middle)) * side })
    }

    /// The ocean `open` that an arc of islands bulges towards, if it lies along most of it.
    fn of_arc(mesh: &SphereMesh, arc: &archipelago::Arc, open: &[bool]) -> Option<Self> {
        let step_km = 0.4 * mesh.avg_edge_rad * EARTH_KM;
        let look = |&(i, out): &(usize, Vec3)| {
            let mut near = i;
            (1..=(COASTAL_KM.1 / step_km) as usize).find_map(|s| {
                near = mesh.nearest_cell_from(walk(mesh.positions[i], out, s as f32 * step_km / EARTH_KM), near);
                open[near].then_some((near, i))
            })
        };
        let coast: Vec<(usize, usize)> = arc.iter().filter_map(look).collect();
        let &(middle, seaward) = arc.get(arc.len() / 2)?;
        (arc.len() >= 4 && 2 * coast.len() > arc.len()).then_some(Self { coast, middle, seaward })
    }
}

/// Runs both, which are long but the work of one thread each. Not on those of `rayon`: waiting for the end of a short loop,
/// one of them could take this up in the meantime.
pub fn at_once<A: Send, B>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B) -> (A, B) {
    std::thread::scope(|s| {
        let a = s.spawn(a);
        let b = b();
        (a.join().unwrap(), b)
    })
}

/// Painted strokes.
struct Stroke {
    /// Distance to their edge, positive inside.
    inner_km: Vec<f32>,
    /// Distance to the line along their middle.
    axis_km: Vec<f32>,
}

impl Stroke {
    fn of(mesh: &SphereMesh, painted: impl Fn(usize) -> bool + Sync) -> Self {
        Self::inside(mesh, signed_km(mesh, painted))
    }

    /// Strokes of a zone & of all that lies around it.
    fn both(mesh: &SphereMesh, painted: impl Fn(usize) -> bool + Sync) -> (Self, Self) {
        let inner_km = signed_km(mesh, painted);
        let outer_km = inner_km.par_iter().map(|d| -d).collect();
        at_once(|| Self::inside(mesh, inner_km), || Self::inside(mesh, outer_km))
    }

    fn inside(mesh: &SphereMesh, inner_km: Vec<f32>) -> Self {
        let middle: Vec<(usize, f32)> = (0..mesh.cell_count())
            .into_par_iter()
            .filter(|&i| inner_km[i] > 0.0 && mesh.neighbors_of(i).iter().all(|&nb| inner_km[nb as usize] <= inner_km[i] + 1.0))
            .map(|i| (i, 0.0))
            .collect();
        let mut axis_km = away_km(mesh, &middle);
        axis_km.par_iter_mut().for_each(|d| *d = d.min(FAR_KM));
        Self { inner_km, axis_km }
    }

    /// Half of the width of the stroke at cell `i`, at least 0 outside of it.
    fn half_km(&self, i: usize) -> f32 {
        self.axis_km[i] + self.inner_km[i].max(0.0)
    }
}

/// Distance of each cell to the edge of a zone, positive inside.
fn signed_km(mesh: &SphereMesh, inside: impl Fn(usize) -> bool + Sync) -> Vec<f32> {
    let inside: Vec<bool> = (0..mesh.cell_count()).into_par_iter().map(|i| inside(i)).collect();
    let half_cell = 0.5 * mesh.avg_edge_rad * EARTH_KM;
    let edge: Vec<(usize, f32)> = (0..inside.len())
        .into_par_iter()
        .filter(|&i| mesh.neighbors_of(i).iter().any(|&nb| inside[nb as usize] != inside[i]))
        .map(|i| (i, half_cell))
        .collect();
    if mesh.avg_edge_rad >= BROAD_RAD {
        let km = away_km(mesh, &edge);
        return km.iter().zip(&inside).map(|(d, &inside)| if inside { d.min(FAR_KM) } else { -d.min(FAR_KM) }).collect();
    }
    // Nothing goes through the edge, which is as close to itself as can be: each side is on its own.
    let side = |own: bool| {
        let edge: Vec<(usize, f32)> = edge.iter().copied().filter(|&(i, _)| inside[i] == own).collect();
        away_within(mesh, &edge, |i| inside[i] == own)
    };
    let (within, around) = at_once(|| side(true), || side(false));
    within.par_iter().zip(&around).zip(&inside).map(|((within, around), &inside)| if inside { within.min(FAR_KM) } else { -around.min(FAR_KM) }).collect()
}

/// Distance of each cell to the closest of `starts`, each with one of its own.
fn away_km(mesh: &SphereMesh, starts: &[(usize, f32)]) -> Vec<f32> {
    if mesh.avg_edge_rad >= BROAD_RAD {
        return spread(mesh, starts, |_, _| 1.0).0;
    }
    away_within(mesh, starts, |_| true)
}

/// The same on a mesh of 10 km, without leaving the cells where `open` holds. The others are at -infinity.
fn away_within(mesh: &SphereMesh, starts: &[(usize, f32)], open: impl Fn(usize) -> bool + Sync) -> Vec<f32> {
    // On millions of cells, each one asks its neighbors which start they are close to: ten times faster, and in a
    // straight line.
    struct Cell {
        at: Vec3,
        km: f32,
        from: u32,
    }
    let mut cells: Vec<Cell> = mesh.positions.par_iter().enumerate().map(|(i, &at)| Cell { at, km: if open(i) { f32::INFINITY } else { f32::NEG_INFINITY }, from: 0 }).collect();
    let starts: Vec<(Vec3, f32, u32)> = starts.iter().map(|&(i, c)| (mesh.positions[i], c, i as u32)).collect();
    for (k, &(_, c, i)) in starts.iter().enumerate() {
        (cells[i as usize].km, cells[i as usize].from) = (c, k as u32);
    }
    let away = |k: u32, at: Vec3| {
        let (start, own_km, _) = starts[k as usize];
        own_km + (start - at).length() * EARTH_KM
    };
    // Cells to spread from, in the order in which they were reached. Most of the time goes into waiting for memory, which
    // answers to many cells at once in loops as short as these: distances are worked out ahead, and again if the cell has
    // changed in the meantime.
    const AHEAD: usize = 256;
    let mut queue: Vec<u32> = starts.iter().map(|s| s.2).collect();
    let mut next = Vec::new();
    while !queue.is_empty() {
        for run in queue.chunks(AHEAD) {
            let (mut froms, mut nbs, mut ways) = ([0u32; AHEAD], [[0u32; 6]; AHEAD], [[[0.0f32; 6]; 3]; AHEAD]);
            for (&i, (from, nbs)) in run.iter().zip(froms.iter_mut().zip(&mut nbs)) {
                *from = cells[i as usize].from;
                // The cell itself in place of a sixth neighbor: nothing to change there
                *nbs = [i; 6];
                let around = mesh.neighbors_of(i as usize);
                nbs[..around.len()].copy_from_slice(around);
            }
            for (from, (nbs, way)) in froms.iter().zip(nbs.iter().zip(&mut ways)).take(run.len()) {
                let start = starts[*from as usize].0;
                for (m, &nb) in nbs.iter().enumerate() {
                    let d = start - cells[nb as usize].at;
                    (way[0][m], way[1][m], way[2][m]) = (d.x, d.y, d.z);
                }
            }
            let mut guess = [[0.0f32; 6]; AHEAD];
            for (from, (guess, [x, y, z])) in froms.iter().zip(guess.iter_mut().zip(&ways)) {
                let own_km = starts[*from as usize].1;
                for m in 0..6 {
                    guess[m] = own_km + Vec3::new(x[m], y[m], z[m]).length() * EARTH_KM;
                }
            }
            for (&i, (guessed, (nbs, km))) in run.iter().zip(froms.iter().zip(nbs.iter().zip(&guess))) {
                let k = cells[i as usize].from;
                for (&nb, &km) in nbs.iter().zip(km) {
                    let cell = &mut cells[nb as usize];
                    let km = if k == *guessed { km } else { away(k, cell.at) };
                    if km < cell.km - 0.01 {
                        (cell.km, cell.from) = (km, k);
                        next.push(nb);
                    }
                }
            }
        }
        std::mem::swap(&mut queue, &mut next);
        next.clear();
    }
    cells.par_iter().map(|c| c.km).collect()
}

/// Cost to go from the closest of `starts`, each with a cost of its own, to every cell, and which one that is.
/// A km between two neighbors costs `toll`.
fn spread(mesh: &SphereMesh, starts: &[(usize, f32)], toll: impl Fn(usize, usize) -> f32) -> (Vec<f32>, Vec<u32>) {
    let key = |v: f32| (v * 256.0) as u64;
    let mut cost = vec![f32::INFINITY; mesh.cell_count()];
    let mut from = vec![0u32; mesh.cell_count()];
    // Cells to spread from by their cost, the lowest first. All those of a shelf are sorted once it is the turn of the
    // first one: a new one seldom comes back to the same shelf.
    let wide = (key(0.5 * mesh.avg_edge_rad * EARTH_KM)).max(1);
    let mut shelves: Vec<Vec<(u64, usize)>> = Vec::new();
    let put = |shelves: &mut Vec<Vec<(u64, usize)>>, k: u64, i: usize| {
        let at = (k / wide) as usize;
        shelves.resize_with(shelves.len().max(at + 1), Vec::new);
        shelves[at].push((k, i));
    };
    for (k, &(i, c)) in starts.iter().enumerate() {
        (cost[i], from[i]) = (c, k as u32);
        put(&mut shelves, key(c), i);
    }
    let mut shelf = 0;
    while shelf < shelves.len() {
        let mut ready = std::mem::take(&mut shelves[shelf]);
        ready.sort_unstable_by(|a, b| b.cmp(a));
        while let Some((k, i)) = ready.pop() {
            if k > key(cost[i]) {
                continue;
            }
            for &nb in mesh.neighbors_of(i) {
                let j = nb as usize;
                let c = cost[i] + (mesh.positions[i] - mesh.positions[j]).length() * EARTH_KM * toll(i, j);
                if c < cost[j] {
                    (cost[j], from[j]) = (c, from[i]);
                    let new = (key(c), j);
                    if new.0 / wide == shelf as u64 {
                        ready.insert(ready.partition_point(|&old| old > new), new);
                    } else {
                        put(&mut shelves, new.0, new.1);
                    }
                }
            }
        }
        shelf += 1;
    }
    (cost, from)
}

/// Patches of neighboring cells where `inside` holds.
pub(crate) fn patches(mesh: &SphereMesh, inside: impl Fn(usize) -> bool) -> Vec<Vec<usize>> {
    let mut seen = vec![false; mesh.cell_count()];
    let mut all = Vec::new();
    for start in 0..seen.len() {
        if seen[start] || !inside(start) {
            continue;
        }
        seen[start] = true;
        let mut patch = vec![start];
        let mut next = 0;
        while next < patch.len() {
            for &nb in mesh.neighbors_of(patch[next]) {
                if !seen[nb as usize] && inside(nb as usize) {
                    seen[nb as usize] = true;
                    patch.push(nb as usize);
                }
            }
            next += 1;
        }
        all.push(patch);
    }
    all
}

/// Solution of a symmetric positive system, given with its right side as last column.
fn solve(mut m: Vec<Vec<f64>>) -> Vec<f64> {
    let n = m.len();
    for k in 0..n {
        let pivot = m[k].clone();
        for row in &mut m[k + 1..] {
            let f = row[k] / pivot[k];
            if f != 0.0 {
                for c in k..=n {
                    row[c] -= f * pivot[c];
                }
            }
        }
    }
    let mut x = vec![0.0; n];
    for k in (0..n).rev() {
        let known: f64 = (k + 1..n).map(|c| m[k][c] * x[c]).sum();
        x[k] = (m[k][n] - known) / m[k][k];
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorldPipeline;
    use world_core::WorldParams;

    /// Two continents, one crossed by a chain & one along whose coast another runs, an archipelago and a trench.
    fn zone(p: Vec3) -> Zone {
        let (lat, lon) = p.to_lat_lon();
        let (lat, lon) = (lat.to_degrees(), lon.to_degrees());
        let oval = |la: f32, lo: f32, h: f32, w: f32| ((lat - la) / h).powi(2) + ((lon - lo) / w).powi(2) < 1.0;
        if oval(20.0, -80.0, 30.0, 45.0) {
            if (lat - 20.0 - 0.3 * (lon + 80.0)).abs() < 4.0 && (lon + 80.0).abs() < 30.0 { Zone::Mountains } else { Zone::Land }
        } else if oval(-15.0, 70.0, 40.0, 30.0) {
            if (lon - 92.0).abs() < 4.0 && (lat + 15.0).abs() < 22.0 { Zone::Mountains } else { Zone::Land }
        } else if oval(5.0, 0.0, 14.0, 18.0) {
            Zone::Islands
        } else if (lon - 150.0).abs() < 2.5 && lat.abs() < 30.0 {
            Zone::Trench
        } else {
            Zone::Sea
        }
    }

    #[test]
    fn seas_have_the_same_zones_when_seen_whole() {
        let finer = crate::refine::fine_mesh();
        for (seed, freedom) in [("a", 0.0), ("b", 0.3), ("c", 1.0)] {
            let sketch = Sketch::draw(1024, 512, freedom, zone);
            let hand = Hand::new(WorldSeed::from_str(seed), &sketch, true);
            let zones = hand.fine_zones(finer);
            let cells = finer.mesh.positions.par_iter().zip(&zones).skip(finer.mesh.cell_count() / 2);
            assert!(cells.all(|(&p, &zone)| hand.zone(p) == zone), "freedom {freedom}");
        }
    }

    /// Reading memory ahead & sorting cells by shelves change no distance, and no start that cells are close to.
    #[test]
    fn distances_are_those_of_plain_queues() {
        let starts = |mesh: &SphereMesh, count: u64| -> Vec<(usize, f32)> {
            let cells: std::collections::BTreeSet<usize> = (0..count).map(|k| (k * k * 7919 % mesh.cell_count() as u64) as usize).collect();
            cells.into_iter().map(|i| (i, (i % 7) as f32 * 30.0)).collect()
        };
        let mesh = SphereMesh::generate(5).cut(world_core::sphere::FINE_CUTS);
        let at = |i: usize| mesh.positions[i];
        for start in [starts(&mesh, 3), starts(&mesh, 900)] {
            let (mut km, mut from) = (vec![f32::INFINITY; mesh.cell_count()], vec![0; mesh.cell_count()]);
            start.iter().enumerate().for_each(|(k, &(i, c))| (km[i], from[i]) = (c, k));
            let mut queue: std::collections::VecDeque<usize> = start.iter().map(|s| s.0).collect();
            while let Some(i) = queue.pop_front() {
                let k = from[i];
                for j in mesh.neighbors_of(i).iter().map(|&nb| nb as usize) {
                    let c = start[k].1 + (at(start[k].0) - at(j)).length() * EARTH_KM;
                    if c < km[j] - 0.01 {
                        (km[j], from[j]) = (c, k);
                        queue.push_back(j);
                    }
                }
            }
            assert!(away_km(&mesh, &start) == km);
        }
        let land = |i: usize| (at(i).x * 9.0).sin() + (at(i).y * 7.0).cos() + at(i).z > 0.8;
        let edge: Vec<(usize, f32)> = (0..mesh.cell_count()).filter(|&i| mesh.neighbors_of(i).iter().any(|&nb| land(nb as usize) != land(i))).map(|i| (i, 0.5 * mesh.avg_edge_rad * EARTH_KM)).collect();
        let whole = away_km(&mesh, &edge);
        assert!(signed_km(&mesh, land).iter().enumerate().all(|(i, &d)| d == if land(i) { whole[i] } else { -whole[i] }));

        let mesh = SphereMesh::generate(6);
        let start = starts(&mesh, 60);
        for least in [1.0f32, 0.01] {
            let toll = |i: usize, j: usize| least * (1.0 + ((i ^ j) % 5) as f32);
            let (mut cost, mut from) = (vec![f32::INFINITY; mesh.cell_count()], vec![0u32; mesh.cell_count()]);
            let mut heap = std::collections::BinaryHeap::new();
            let key = |c: f32, i: usize| Reverse(((c * 256.0) as u64, i));
            for (&(i, c), k) in start.iter().zip(0..) {
                (cost[i], from[i]) = (c, k);
                heap.push(key(c, i));
            }
            while let Some(Reverse((k, i))) = heap.pop() {
                for j in mesh.neighbors_of(i).iter().map(|&nb| nb as usize).filter(|_| k <= (cost[i] * 256.0) as u64).collect::<Vec<_>>() {
                    let c = cost[i] + (mesh.positions[i] - mesh.positions[j]).length() * EARTH_KM * toll(i, j);
                    if c < cost[j] {
                        (cost[j], from[j]) = (c, from[i]);
                        heap.push(key(c, j));
                    }
                }
            }
            assert!(spread(&mesh, &start, toll) == (cost, from), "{least}");
        }
    }

    /// Cells of 10 km start from a relief whose coasts are already low: they must not go down again.
    #[test]
    fn a_coast_held_twice_stays_the_same() {
        let mesh = SphereMesh::generate(6);
        let km: Vec<f32> = mesh.positions.iter().map(|p| p.y.asin() * EARTH_KM).collect();
        let (hills, calm) = (Noise3D::new(7), vec![0.0; km.len()]);
        let mut once: Vec<f32> = km.iter().map(|&d| if d > 0.0 { 2500.0 } else { -3000.0 }).collect();
        hold_coast(&mesh, &hills, &km, &[], &calm, &mut once);
        assert!((0..km.len()).any(|i| km[i] > 0.0 && once[i] < 2000.0) && once.iter().any(|&h| h > 2400.0));
        let mut twice = once.clone();
        hold_coast(&mesh, &hills, &km, &km, &calm, &mut twice);
        for i in 0..km.len() {
            assert!((twice[i] - once[i]).abs() < 12.0, "{} km from the coast: {} m, then {} m", km[i], once[i], twice[i]);
        }
    }

    fn world(seed: &str, subdivision: u32, freedom: f32, drift_myr: f32) -> WorldSnapshot {
        let mut p = WorldParams::from_preset("terrestre", seed);
        p.mesh.subdivision = subdivision;
        p.tectonics.drift_myr = drift_myr;
        p.sketch = Some(Sketch::draw(1024, 512, freedom, zone));
        WorldPipeline::new().generate(p)
    }

    fn cells(n: usize, f: impl Fn(usize) -> bool) -> f32 {
        (0..n).filter(|&i| f(i)).count() as f32
    }

    #[test]
    fn a_world_follows_its_sketch() {
        let check = |seed: &str, freedom: f32, alike: f32| {
            let w = world(seed, 6, freedom, 0.0);
            let (h, tec) = (&w.elevation.elevation_m, &w.tectonics);
            let n = h.len();
            let asked: Vec<Zone> = w.mesh.positions.iter().map(|&p| zone(p)).collect();
            let mean = |z: Zone, v: &dyn Fn(usize) -> f32| (0..n).filter(|&i| asked[i] == z).map(v).sum::<f32>() / cells(n, |i| asked[i] == z);
            let land = |i: usize| matches!(asked[i], Zone::Land | Zone::Mountains);
            let open = |i: usize| asked[i] != Zone::Islands;
            let kept = cells(n, |i| land(i) && h[i] > 0.0) / cells(n, land);
            assert!(kept > alike, "{seed}, {freedom}: only {kept} of the drawn land is there");
            // Volcanic islands come by themselves.
            let new = cells(n, |i| open(i) && !land(i) && h[i] > 0.0) / cells(n, land);
            assert!(new < 0.25, "{seed}, {freedom}: {new} of land nobody drew");

            let islands = mean(Zone::Islands, &|i| (h[i] > 0.0) as u8 as f32);
            assert!((0.12..0.32).contains(&islands), "{seed}, {freedom}: islands cover {islands} of the archipelago");
            let (peaks, plains) = (mean(Zone::Mountains, &|i| h[i]), mean(Zone::Land, &|i| h[i]));
            assert!(peaks > 1300.0 && peaks > 2.3 * plains, "{seed}, {freedom}: {peaks} m in the chains, {plains} m in the plains");
            assert!((4000.0..9500.0).contains(&w.stats.max_elevation_m), "{seed}, {freedom}: {} m", w.stats.max_elevation_m);

            // Plates push against each other under the chains & the trench.
            let edge = |i: usize| tec.boundary_cell[i] == i as u32;
            for z in [Zone::Mountains, Zone::Trench] {
                let pushed = cells(n, |i| asked[i] == z && edge(i) && tec.boundary_stress[i] > 0.1) / cells(n, |i| asked[i] == z && edge(i));
                assert!(pushed > 0.85, "{seed}, {freedom}: plates only push along {pushed} of the {z:?}");
            }
            let deepest = (0..n).filter(|&i| asked[i] == Zone::Trench).map(|i| h[i]).fold(0.0, f32::min);
            assert!(deepest < -6000.0, "{seed}, {freedom}: the trench is only {deepest} m deep");
        };
        std::thread::scope(|s| {
            for (seed, freedom, alike) in [("terra-001", 0.0, 0.95), ("gamma", 0.25, 0.92), ("zephyr", 0.25, 0.92), ("alpha", 1.0, 0.80)] {
                s.spawn(move || check(seed, freedom, alike));
            }
        });
    }

    #[test]
    fn the_sea_floor_sinks_under_coastal_chains() {
        // A chain along the west coast of a continent, one in the middle of another, beside a channel, and one alone in
        // the sea.
        let place = |p: Vec3| {
            let (lat, lon) = p.to_lat_lon();
            (lat.to_degrees(), lon.to_degrees())
        };
        let chain = move |p: Vec3| {
            let (lat, lon) = place(p);
            let bent = lon - 0.004 * lat * lat;
            match () {
                _ if lat.abs() < 32.0 && (bent - 74.0).abs() < 2.2 => 1,
                _ if lat.abs() < 20.0 && (lon + 60.0).abs() < 2.2 => 2,
                _ if (lat + 5.0).abs() < 22.0 && (lon - 0.01 * lat * lat + 140.0).abs() < 2.2 => 3,
                _ => 0,
            }
        };
        let zone = move |p: Vec3| {
            let (lat, lon) = place(p);
            let west = lat.abs() < 42.0 && (30.0..80.0 + 0.004 * lat * lat).contains(&lon);
            let middle = lat.abs() < 40.0 && (-95.0..-25.0).contains(&lon);
            let channel = (lon + 54.0).abs() < 1.5 && lat < 15.0;
            if chain(p) > 0 { Zone::Mountains } else if west || (middle && !channel) { Zone::Land } else { Zone::Sea }
        };
        std::thread::scope(|s| {
            for (seed, freedom) in [("terra-001", 0.25), ("gamma", 0.25), ("zephyr", 0.1), ("alpha", 0.6)] {
                s.spawn(move || {
                    let mut p = WorldParams::from_preset("terrestre", seed);
                    p.tectonics.drift_myr = 0.0;
                    p.sketch = Some(Sketch::draw(1024, 512, freedom, zone));
                    let w = WorldPipeline::new().generate(p);
                    let (mesh, tec, n) = (&w.mesh, &w.tectonics, w.mesh.cell_count());
                    let volcanoes: Vec<Vec3> = crate::volcanism::sites(&w).iter().map(|s| s.pos).collect();
                    for (which, coastal) in [(1, true), (2, false), (3, true)] {
                        let cells_of: Vec<usize> = (0..n).filter(|&i| chain(mesh.positions[i]) == which).collect();
                        let share = |kind: BoundaryType| cells_of.iter().filter(|&&i| tec.boundary_type[i] == kind).count() as f32 / cells_of.len() as f32;
                        let near = |p: Vec3, km: f32| cells_of.iter().any(|&i| (mesh.positions[i] - p).length() * EARTH_KM < km);
                        let fuming = volcanoes.iter().filter(|&&v| near(v, 250.0)).count();
                        let deepest = (0..n).filter(|&i| near(mesh.positions[i], 700.0)).map(|i| tec.trench_depth_m[i]).fold(0.0, f32::min);
                        let (sinks, collides) = (share(BoundaryType::SubductionContinental), share(BoundaryType::Collision));
                        println!("{seed} {which}: {sinks:.2} above a sinking floor, {collides:.2} in a collision, {fuming} volcanoes, trench {deepest:.0} m");
                        if coastal {
                            assert!(sinks > 0.5 && collides < 0.05, "{seed}, chain {which}: {sinks} above a sinking floor, {collides} in a collision");
                            assert!(fuming >= 8 && deepest < -1500.0, "{seed}, chain {which}: {fuming} volcanoes, trench of {deepest} m");
                        } else {
                            assert!(collides > 0.8 && fuming == 0, "{seed}, chain {which}: {collides} in a collision, {fuming} volcanoes");
                        }
                    }
                    // No boundary crosses the continent that bears no chain inside.
                    let split = (0..n).filter(|&i| place(mesh.positions[i]).1 > 20.0 && tec.is_continental[i])
                        .filter(|&i| mesh.neighbors_of(i).iter().any(|&nb| tec.is_continental[nb as usize] && tec.plate_id[nb as usize] != tec.plate_id[i]))
                        .count();
                    assert!(split < 20, "{seed}: plates split the continent along {split} cells");
                });
            }
        });
    }

    #[test]
    fn narrow_lands_and_straits_hold() {
        // Two lands joined by an isthmus 5 degrees wide; two others parted by a strait as wide.
        let zone = |p: Vec3| {
            let (lat, lon) = p.to_lat_lon();
            let (lat, lon) = (lat.to_degrees(), lon.to_degrees());
            let side = (15.0..45.0).contains(&lon.abs());
            let land = if lat > 0.0 { (10.0..50.0).contains(&lat) && (side || lon.abs() < 15.0 && (lat - 30.0).abs() < 2.5) } else { (-50.0..-10.0).contains(&lat) && lon.abs() < 45.0 && lon.abs() > 2.5 };
            if land { Zone::Land } else { Zone::Sea }
        };
        let mesh = SphereMesh::generate(7);
        let sketch = Sketch::draw(1024, 512, 0.25, zone);
        for seed in ["terra-001", "gamma", "zephyr", "alpha", "orion", "aethel"] {
            let d = Drawing::read(&mesh, WorldSeed::from_str(seed), &sketch, false);
            let at = |lat: f32, lon: f32| mesh.nearest_cell(Vec3::from_lat_lon(lat.to_radians(), lon.to_radians()));
            let lands = patches(&mesh, |i| d.shore_km[i] > 0.0);
            let land_of = |i: usize| lands.iter().position(|l| l.contains(&i));
            assert_eq!(land_of(at(30.0, 28.0)), land_of(at(30.0, -28.0)), "{seed}: the isthmus is cut");
            assert_ne!(land_of(at(-30.0, 28.0)), land_of(at(-30.0, -28.0)), "{seed}: the strait is closed");
        }
    }

    #[test]
    fn any_sketch_makes_a_world() {
        let near = |p: Vec3, lat: f32, lon: f32, deg: f32| p.dot(Vec3::from_lat_lon(lat.to_radians(), lon.to_radians())) > deg.to_radians().cos();
        let sketches: [(&str, &(dyn Fn(Vec3) -> Zone + Sync)); 7] = [
            ("land everywhere", &|_| Zone::Land),
            ("mountains everywhere", &|_| Zone::Mountains),
            ("islands everywhere", &|_| Zone::Islands),
            ("a speck of land", &|p| if near(p, 10.0, 20.0, 0.6) { Zone::Land } else { Zone::Sea }),
            ("polar continent", &|p| if near(p, 90.0, 0.0, 25.0) { if near(p, 88.0, 40.0, 5.0) { Zone::Mountains } else { Zone::Land } } else { Zone::Sea }),
            ("a chain rising from the sea", &|p| if p.y.abs() < 0.04 { Zone::Mountains } else { Zone::Sea }),
            ("trenches everywhere", &|p| if near(p, 0.0, 0.0, 8.0) { Zone::Land } else { Zone::Trench }),
        ];
        std::thread::scope(|s| {
            for (name, zone) in sketches {
                s.spawn(move || {
                    for (subdivision, drift_myr) in [(4, 0.0), (5, 0.0), (5, 120.0)] {
                        let mut p = WorldParams::from_preset("terrestre", "gamma");
                        p.mesh.subdivision = subdivision;
                        p.tectonics.drift_myr = drift_myr;
                        p.sketch = Some(Sketch::draw(1024, 512, 0.5, zone));
                        let w = WorldPipeline::new().generate(p);
                        let fine = |v: &[f32]| v.iter().all(|v| v.is_finite());
                        assert!(fine(&w.elevation.elevation_m) && fine(&w.climate.temperature_c), "{name}");
                        println!("{name}, {drift_myr} Ma: {:.3} of land, {:.0} m", w.stats.land_fraction, w.stats.max_elevation_m);
                    }
                });
            }
        });
    }

    #[test]
    fn drawn_continents_can_drift() {
        let (start, later) = (world("terra-001", 6, 0.25, 0.0), world("terra-001", 6, 0.25, 100.0));
        let (a, b) = (start.stats.land_fraction, later.stats.land_fraction);
        assert!((a - b).abs() < 0.3 * a, "{a} of land, then {b}");
        let moved = cells(start.mesh.cell_count(), |i| (start.elevation.elevation_m[i] > 0.0) != (later.elevation.elevation_m[i] > 0.0));
        assert!(moved > 0.05 * start.mesh.cell_count() as f32, "Nothing moved");
    }

    #[test]
    fn what_was_not_drawn_lives_like_any_world() {
        // Only the coasts of a natural world are drawn: mountains & rivers must come by themselves.
        for seed in ["terra-001", "gamma"] {
            let mut p = WorldParams::from_preset("terrestre", seed);
            p.mesh.subdivision = 6;
            let first = WorldPipeline::new().generate(p.clone());
            let traced = trace(&first, 1024, 512);
            p.tectonics.drift_myr = 0.0;
            p.sketch = Some(Sketch::draw(1024, 512, 0.1, |d| if matches!(traced.zone_at(d), Zone::Land | Zone::Mountains) { Zone::Land } else { Zone::Sea }));
            let second = WorldPipeline::new().generate(p);
            // Share of the land that is high, and that bears a river
            let shares = |w: &WorldSnapshot| {
                let h = &w.elevation.elevation_m;
                let land = cells(h.len(), |i| h[i] > 0.0);
                (cells(h.len(), |i| h[i] > 1500.0) / land, cells(h.len(), |i| h[i] > 0.0 && w.hydro.discharge_m3s[i] > 500.0) / land)
            };
            let ((high, wet), (drawn_high, drawn_wet)) = (shares(&first), shares(&second));
            assert!(drawn_high > 0.5 * high && drawn_high < 2.5 * high, "{seed}: {drawn_high} of the land is high, {high} in the natural world");
            assert!(drawn_wet > 0.7 * wet && drawn_wet < 1.4 * wet, "{seed}: rivers cover {drawn_wet} of the land, {wet} in the natural world");
        }
    }

    #[test]
    fn a_traced_world_comes_out_alike() {
        let mut p = WorldParams::from_preset("terrestre", "terra-001");
        p.mesh.subdivision = 6;
        let first = WorldPipeline::new().generate(p.clone());
        p.tectonics.drift_myr = 0.0;
        p.sketch = Some(trace(&first, 1024, 512));
        let second = WorldPipeline::new().generate(p);
        let (a, b) = (&first.elevation.elevation_m, &second.elevation.elevation_m);
        let alike = cells(a.len(), |i| a[i] > 0.0 && b[i] > 0.0) / cells(a.len(), |i| a[i] > 0.0 || b[i] > 0.0);
        assert!(alike > 0.85, "{alike} of the land is the same");
    }
}
