//! Where volcanoes are born.
//!
//! * **Mantle plumes** ([`Plumes`]) stay in place while plates slide over them. Each builds a volcano
//!   until its plate has carried it too far to be fed, then the next one: a chain that grows older,
//!   lower & more worn downstream (Hawaii). Most rise from the edges of two hot provinces at the
//!   bottom of the mantle (Burke & Torsvik), and arrive with a flood of basalt.
//! * **Arcs** ([`sites`]) stand above the line where the sinking plate reaches ~110 km deep and its
//!   water melts the mantle: a front parallel to the trench, nearer when the slab is steep, silent
//!   where it lies flat (Peru, Pampas).
//! * **Rifts**: calderas & cinder cones along the axis of the segments that hold magma, and a few
//!   giants on the shoulders (Kilimanjaro).
//!
//! Colliding continents and stable interiors have none.

use std::collections::VecDeque;
use std::f32::consts::TAU;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::rng::Rng64;
use world_core::{BoundaryType, PlumeVolcano, SphereMesh, TectonicState, WorldSeed};

use crate::WorldSnapshot;

/// Deterministic pseudo-random number in `[0, 1)`.
pub fn hash01(cell: usize, salt: u32) -> f32 {
    let mut v = (cell as u32).wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA6B);
    v = (v ^ (v >> 15)).wrapping_mul(0x2C1B_3C6D);
    v = (v ^ (v >> 12)).wrapping_mul(0x297A_2D39);
    ((v ^ (v >> 15)) >> 8) as f32 / (1u32 << 24) as f32
}

/// Point at `angle` radians of `from`, towards the tangent unit vector `to`.
pub fn walk(from: Vec3, to: Vec3, angle: f32) -> Vec3 {
    (from * angle.cos() + to * angle.sin()).normalize()
}

/// Part of `v` that lies on the ground at `at`, as a unit vector.
fn tangent(v: Vec3, at: Vec3) -> Vec3 {
    let flat = v - at * at.dot(v);
    if flat.length_sq() > 1e-14 { flat.normalize() } else { at.tangent_basis().0 }
}

// ---------------------------------------------------------------------------------------------
// Mantle plumes
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Plume {
    pos: Vec3,
    /// Magma brought to the surface, 1 being ordinary.
    flux: f32,
    /// When its head reaches the surface, in Ma of simulation (negative: before the start).
    birth_myr: f32,
}

/// Duration of a step of the simulation of plumes (Ma).
const PULSE_MYR: f32 = 0.5;
/// Volume at which a volcano is too heavy for magma to climb to its top, which finds another way.
const FULL: f32 = 5.0;

/// Mantle plumes & all the volcanoes they have built.
#[derive(Clone, Debug)]
pub struct Plumes {
    plumes: Vec<Plume>,
    pub volcanoes: Vec<PlumeVolcano>,
    rng: Rng64,
    noise: Noise3D,
    /// Radians per km.
    km: f32,
}

impl Plumes {
    pub fn new(seed: WorldSeed, count: usize, radius_km: f32) -> Self {
        let mut rng = seed.stage("tectonics_hotspots");
        // Two hot provinces face each other at the bottom of the mantle, as under Africa & the Pacific.
        let province = rng.unit_sphere();
        let mut plumes: Vec<Plume> = Vec::with_capacity(count);
        for k in 0..count {
            let mut pos = rng.unit_sphere();
            for _ in 0..40 {
                pos = if rng.next_f32() < 0.75 {
                    let center = if k % 2 == 0 { province } else { province * -1.0 };
                    let (east, north) = center.tangent_basis();
                    let turn = rng.range_f32(0.0, TAU);
                    walk(center, east * turn.cos() + north * turn.sin(), rng.range_f32(0.55, 0.95))
                } else {
                    rng.unit_sphere()
                };
                // Two plumes too close to each other would have merged on their way up.
                if plumes.iter().all(|p| p.pos.dot(pos) < 0.95) {
                    break;
                }
            }
            plumes.push(Plume {
                pos,
                flux: rng.range_f32(0.55, 1.45),
                birth_myr: if k % 3 == 2 { rng.range_f32(5.0, 130.0) } else { -1.0 },
            });
        }
        Self { plumes, volcanoes: Vec::new(), rng, noise: Noise3D::new(seed.stage_u64("tectonics_traps")), km: 1.0 / radius_km }
    }

    /// Lets `span` Ma go by, up to the time `now` (Ma). `motion` gives the rotation of each plate, in
    /// radians per Ma around an axis.
    pub fn advance(&mut self, mesh: &SphereMesh, plate_id: &[u16], continental: &[bool], crust_age_myr: &[f32], motion: &[(Vec3, f32)], now: f32, span: f32) {
        let km = self.km;
        let cells: Vec<usize> = self.plumes.iter().map(|p| mesh.nearest_cell(p.pos)).collect();
        for pulse in 1..=(span / PULSE_MYR).round() as usize {
            let time = now - span + pulse as f32 * PULSE_MYR;
            for v in &mut self.volcanoes {
                let (axis, speed) = motion[v.plate as usize];
                v.pos = v.pos.rotate_around(axis, speed * PULSE_MYR).normalize();
                v.age_myr += PULSE_MYR;
                v.idle_myr += PULSE_MYR;
            }
            for (k, &cell) in cells.iter().enumerate() {
                let Plume { pos, flux, birth_myr } = self.plumes[k];
                if time < birth_myr {
                    continue;
                }
                let (plate, land) = (plate_id[cell], continental[cell]);
                let new = |pos, volume, flood| PlumeVolcano { pos, plate, plume: k as u16, continental: land, age_myr: 0.0, idle_myr: 0.0, volume, flood };
                if birth_myr >= 0.0 && time - PULSE_MYR < birth_myr {
                    // The head of the plume melts all at once, over a region 1000 km wide.
                    self.volcanoes.push(new(pos, flux, true));
                }
                // The load of a volcano bends the plate & squeezes the cracks around it: the thicker
                // the plate, the further the next one opens (ten Brink 1991).
                let elastic_km = if land { 38.0 } else { (2.7 * crust_age_myr[cell].max(1.0).sqrt()).clamp(8.0, 35.0) };
                let spacing = 85.0 * (elastic_km / 25.0f32).powf(0.75) * km;
                let mut fed: Vec<(usize, f32)> = Vec::new();
                let mut open = false;
                for (n, v) in self.volcanoes.iter().enumerate() {
                    let gap = (v.pos - pos).length() / spacing;
                    if v.plume as usize == k && v.plate == plate && !v.flood && gap < 1.3 {
                        fed.push((n, (-2.0 * gap * gap).exp() * if v.volume < FULL { 1.0 } else { 0.15 }));
                        open |= gap < 1.0 && v.volume < FULL;
                    }
                }
                if !open {
                    // Volcanoes of a chain stand by turns on both sides of the track of the plume.
                    let (axis, speed) = motion[plate as usize];
                    let along = tangent(axis.cross(pos) * speed, pos);
                    let side = pos.cross(along) * if self.volcanoes.len() % 2 == 0 { 1.0 } else { -1.0 };
                    let fresh = (0..12).find_map(|n| {
                        let at = if n == 0 {
                            walk(pos, side, self.rng.range_f32(0.05, 0.25) * spacing)
                        } else {
                            let turn = self.rng.range_f32(0.0, TAU);
                            walk(pos, along * turn.cos() + side * turn.sin(), self.rng.range_f32(0.3, 1.2) * spacing)
                        };
                        fed.iter().all(|&(v, _)| (self.volcanoes[v].pos - at).length() > 0.62 * spacing).then_some(at)
                    });
                    if let Some(at) = fresh {
                        fed.push((self.volcanoes.len(), 1.0));
                        self.volcanoes.push(new(at, 0.0, false));
                    }
                }
                let total: f32 = fed.iter().map(|f| f.1).sum();
                for (n, share) in fed {
                    let v = &mut self.volcanoes[n];
                    v.volume += flux * PULSE_MYR * share / total.max(1e-6);
                    if share > 0.25 * total {
                        v.idle_myr = 0.0;
                    }
                }
            }
        }
        // Trenches swallow the volcanoes of the sea floor; land keeps its own.
        let mut keep = Vec::with_capacity(self.volcanoes.len());
        for v in &mut self.volcanoes {
            let cell = mesh.nearest_cell(v.pos);
            let here = plate_id[cell];
            if here != v.plate {
                let velocity = |p: u16| motion[p as usize].0.cross(v.pos) * motion[p as usize].1;
                let back = walk(v.pos, tangent(velocity(v.plate) * -1.0, v.pos), 1.5 * mesh.avg_edge_rad);
                let closing = (velocity(v.plate) - velocity(here)).dot(v.pos - back) > 0.0;
                if closing && !v.continental {
                    keep.push(false);
                    continue;
                }
                v.plate = here;
            }
            keep.push(true);
        }
        let mut kept = keep.into_iter();
        self.volcanoes.retain(|_| kept.next().unwrap());
    }

    /// Relief in each cell (m): volcanoes & lava plateaus, then the wide swell of the hot mantle.
    pub fn relief(&self, mesh: &SphereMesh, plate_id: &[u16], now: f32) -> (Vec<f32>, Vec<f32>) {
        let n = mesh.cell_count();
        let (mut lift, mut swell) = (vec![0.0f32; n], vec![0.0f32; n]);
        let mut seen = vec![u32::MAX; n];
        let mut queue = VecDeque::new();
        // Calls `f` on every cell within `reach` of `pos`, with its distance.
        let mut around = |mark: u32, pos: Vec3, reach: f32, f: &mut dyn FnMut(usize, f32)| {
            let first = mesh.nearest_cell(pos);
            seen[first] = mark;
            queue.push_back(first);
            while let Some(i) = queue.pop_front() {
                f(i, (mesh.positions[i] - pos).length());
                for &nb in mesh.neighbors_of(i) {
                    if seen[nb as usize] != mark && (mesh.positions[nb as usize] - pos).length() < reach {
                        seen[nb as usize] = mark;
                        queue.push_back(nb as usize);
                    }
                }
            }
        };
        // Neighbors merge into a ridge: norm of order 3 of their heights.
        let wide = 0.9 * mesh.avg_edge_rad;
        for (k, v) in self.volcanoes.iter().enumerate().filter(|(_, v)| !v.flood) {
            let peak = v.pedestal_m();
            around(k as u32, v.pos, 2.6 * wide, &mut |i, d| lift[i] += (peak * (-(d / wide).powi(2)).exp()).powi(3));
        }
        lift.iter_mut().for_each(|h| *h = h.cbrt());
        for (k, v) in self.volcanoes.iter().enumerate().filter(|(_, v)| v.flood) {
            let radius = 480.0 * v.volume.sqrt() * self.km;
            let (tall, lasts) = if v.continental { (760.0, 260.0) } else { (2100.0, 400.0) };
            let height = tall * (-v.age_myr / lasts).exp();
            let shift = Vec3::new(3.0 * k as f32, 1.7, 5.9);
            around(k as u32, v.pos, 1.5 * radius, &mut |i, d| {
                if plate_id[i] == v.plate {
                    let ragged = self.noise.fbm((mesh.positions[i] - v.pos) * (1.6 / radius) + shift, 4, 1.0, 2.1, 0.55);
                    lift[i] = lift[i].max(height * (1.0 - smoothstep(0.60, 1.0, d / radius + 0.7 * ragged)));
                }
            });
        }
        for (k, p) in self.plumes.iter().enumerate().filter(|(_, p)| now > p.birth_myr && now > 0.0) {
            let radius = 380.0 * self.km;
            let height = 850.0 * p.flux.sqrt();
            around((self.volcanoes.len() + k) as u32, p.pos, 2.5 * radius, &mut |i, d| swell[i] += height * (-(d / radius).powi(2)).exp());
        }
        (lift, swell)
    }
}

// ---------------------------------------------------------------------------------------------
// Volcanoes of plate boundaries
// ---------------------------------------------------------------------------------------------

/// Why there is a volcano at a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    /// Front of a subduction zone.
    Arc,
    /// Weaker second row, further from the trench.
    SecondRow,
    /// Stretched crust behind the arc: small scattered eruptions.
    BackArc,
    RiftAxis,
    RiftShoulder,
    /// Above a plume or carried away from it; the number is that of the volcano in
    /// [`TectonicState::plume_volcanoes`].
    Plume(u32),
}

#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub pos: Vec3,
    pub setting: Setting,
    /// Direction of the cracks through which magma climbs.
    pub axis: Vec3,
    /// Supply of magma, about 1.
    pub vigor: f32,
}

/// Depth at which the sinking plate releases the water that melts the mantle (km).
const MELT_DEPTH_KM: f32 = 110.0;
/// Below this dip the slab chills the mantle instead (degrees).
const FLAT_DEG: f32 = 15.5;

/// Point of a plate boundary, once the zigzag of cells has been smoothed out.
#[derive(Clone, Copy)]
struct Knot {
    pos: Vec3,
    /// Away from the boundary, into the plate that bears the volcanoes.
    inward: Vec3,
    /// Age of the plate that sinks (Ma).
    slab_myr: f32,
    pull: f32,
}

/// Smooth line through the boundary cells `on`; `None` elsewhere.
fn boundary_line(mesh: &SphereMesh, tec: &TectonicState, on: &[bool], passes: usize) -> Vec<Option<Knot>> {
    let mut line: Vec<Option<Knot>> = (0..on.len())
        .map(|i| {
            if !on[i] {
                return None;
            }
            let others: Vec<usize> = mesh.neighbors_of(i).iter().map(|&c| c as usize).filter(|&c| tec.plate_id[c] != tec.plate_id[i]).collect();
            let count = others.len().max(1) as f32;
            let across = others.iter().fold(Vec3::ZERO, |s, &c| s + mesh.positions[c]) * (1.0 / count);
            Some(Knot {
                pos: (mesh.positions[i] + across).normalize(),
                inward: tangent(mesh.positions[i] - across, mesh.positions[i]),
                slab_myr: others.iter().map(|&c| tec.crust_age_myr[c].min(200.0)).sum::<f32>() / count,
                pull: tec.boundary_stress[i].abs(),
            })
        })
        .collect();
    for _ in 0..passes {
        line = (0..on.len())
            .map(|i| {
                let mut sum = line[i]?;
                let mut count = 1.0;
                for k in mesh.neighbors_of(i).iter().filter_map(|&c| line[c as usize].filter(|_| tec.plate_id[c as usize] == tec.plate_id[i])) {
                    sum.pos = sum.pos + k.pos;
                    sum.inward = sum.inward + k.inward;
                    sum.slab_myr += k.slab_myr;
                    sum.pull += k.pull;
                    count += 1.0;
                }
                let pos = sum.pos.normalize();
                Some(Knot { pos, inward: tangent(sum.inward, pos), slab_myr: sum.slab_myr / count, pull: sum.pull / count })
            })
            .collect();
    }
    line
}

/// Visits the line from one end to the other by steps of a few km.
fn follow(mesh: &SphereMesh, line: &[Option<Knot>], step: f32, f: &mut dyn FnMut(usize, &Knot, Vec3)) {
    let mut seen = vec![false; line.len()];
    let linked = |i: usize| mesh.neighbors_of(i).iter().map(|&c| c as usize).filter(|&c| line[c].is_some());
    let mut starts: Vec<usize> = (0..line.len()).filter(|&i| line[i].is_some()).collect();
    // Ends of lines first.
    starts.sort_by_key(|&i| (linked(i).count(), i));
    let mut queue = VecDeque::new();
    for start in starts {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        queue.push_back(start);
        while let Some(i) = queue.pop_front() {
            let a = line[i].unwrap();
            for c in linked(i) {
                if seen[c] {
                    continue;
                }
                seen[c] = true;
                queue.push_back(c);
                let b = line[c].unwrap();
                let along = tangent(b.pos - a.pos, a.pos);
                let steps = ((b.pos - a.pos).length() / step).ceil().max(1.0) as usize;
                for s in 0..steps {
                    let t = s as f32 / steps as f32;
                    let pos = (a.pos * (1.0 - t) + b.pos * t).normalize();
                    let k = Knot { pos, inward: tangent(a.inward * (1.0 - t) + b.inward * t, pos), slab_myr: lerp(a.slab_myr, b.slab_myr, t), pull: lerp(a.pull, b.pull, t) };
                    f(i, &k, along);
                }
            }
        }
    }
}

/// Distance from the trench to the volcanic front (km), `None` above a slab that lies flat.
fn arc_distance_km(noise: &Noise3D, k: &Knot, on_continent: bool) -> Option<f32> {
    let wave = (noise.fbm(k.pos + Vec3::new(1.3, 7.7, 4.1), 3, 5.0, 2.1, 0.45) * 2.4).clamp(-1.0, 1.0);
    // Old sea floor is heavy & sinks steeply; thick continents hold the slab up.
    let dip = 27.0 + 9.0 * (k.slab_myr / 120.0).min(1.4) - if on_continent { 4.0 } else { 0.0 } + 13.0 * wave;
    (dip > FLAT_DEG).then(|| (MELT_DEPTH_KM / dip.to_radians().tan()).clamp(120.0, 340.0))
}

/// Volcanoes of the world, the most constrained first.
pub fn sites(world: &WorldSnapshot) -> Vec<Site> {
    let (mesh, tec) = (&world.plate_mesh, &world.plates);
    let noise = Noise3D::new(WorldSeed::from_str(&world.params.seed).stage_u64("volcanic_arcs"));
    let km = 1.0 / world.params.planet.radius_km;
    let n = mesh.cell_count();
    let mut out: Vec<Site> = Vec::new();

    for (k, v) in tec.plume_volcanoes.iter().enumerate().filter(|(_, v)| !v.flood && v.volume > 0.25) {
        // Rift zones of a shield run along the chain.
        let along = tangent(tec.plate_velocity[mesh.nearest_cell(v.pos)], v.pos);
        let turn = 1.2 * (hash01(k, 40) - 0.5);
        let axis = along * turn.cos() + v.pos.cross(along) * turn.sin();
        out.push(Site { pos: v.pos, setting: Setting::Plume(k as u32), axis, vigor: v.size() });
    }
    let plumes = out.len();
    let clear = |out: &[Site], pos: Vec3, gap: f32| out.iter().all(|s| (s.pos - pos).length() > gap);

    let front = |i: usize, kind: &[BoundaryType]| tec.boundary_cell[i] == i as u32 && kind.contains(&tec.boundary_type[i]);
    let on: Vec<bool> = (0..n).map(|i| front(i, &[BoundaryType::SubductionOceanic, BoundaryType::SubductionContinental]) && !tec.subducting[i]).collect();
    let line = boundary_line(mesh, tec, &on, 6);
    follow(mesh, &line, 4.0 * km, &mut |i, k, along| {
        let Some(distance) = arc_distance_km(&noise, k, tec.is_continental[i]) else { return };
        let pos = walk(k.pos, k.inward, distance * km);
        // Evenly spaced along a segment, more or less so from one to the next: 35 to 85 km.
        let spacing = 58.0 + 60.0 * noise.fbm(pos + Vec3::new(9.2, 3.3, 0.8), 2, 9.0, 2.1, 0.5);
        if !clear(&out[plumes..], pos, spacing.clamp(35.0, 85.0) * km) || !clear(&out[..plumes], pos, 40.0 * km) {
            return;
        }
        let cell = mesh.nearest_cell_from(pos, i);
        // Nor where the plate itself is about to sink under a third one.
        if tec.plate_id[cell] != tec.plate_id[i] || tec.subducting[cell] {
            return;
        }
        let id = out.len() + 7000;
        let r = |salt| hash01(id, salt);
        let vigor = (0.7 + 0.5 * k.pull) * lerp(0.8, 1.2, r(41));
        // The front itself is sharp: volcanoes stray by a few km only.
        let pos = walk(pos, k.inward, 9.0 * (r(42) - 0.35) * km);
        out.push(Site { pos, setting: Setting::Arc, axis: if r(43) < 0.6 { k.inward } else { along }, vigor });
        let behind = |far: f32| walk(pos, k.inward, far * km);
        if r(44) < 0.20 {
            out.push(Site { pos: behind(28.0 + 30.0 * r(45)), setting: Setting::SecondRow, axis: k.inward, vigor: 0.6 * vigor });
        } else if r(44) < 0.30 && tec.is_continental[i] {
            out.push(Site { pos: behind(90.0 + 110.0 * r(45)), setting: Setting::BackArc, axis: along, vigor });
        }
    });

    // Scraps of a trench too short to drag a plate down feed no lone volcano.
    let fronts: Vec<Vec3> = out.iter().filter(|s| s.setting == Setting::Arc).map(|s| s.pos).collect();
    out.retain(|s| matches!(s.setting, Setting::Plume(_)) || fronts.iter().filter(|&&f| (f - s.pos).length() < 130.0 * km).count() > (s.setting == Setting::Arc) as usize);

    let on: Vec<bool> = (0..n).map(|i| front(i, &[BoundaryType::ContinentalRift])).collect();
    let line = boundary_line(mesh, tec, &on, 4);
    let arcs = out.len();
    let mut giants: Vec<Vec3> = Vec::new();
    follow(mesh, &line, 4.0 * km, &mut |i, k, along| {
        // Magma only reaches some segments, all of them close to a plume.
        let fed = noise.fbm(k.pos + Vec3::new(5.5, 0.4, 8.3), 2, 6.0, 2.1, 0.5) * 2.4 + 1.2 * smoothstep(100.0, 600.0, tec.swell_m[i]);
        if fed < 0.05 {
            return;
        }
        let spacing = lerp(75.0, 42.0, fed.min(1.0)) * km;
        if !clear(&out[arcs..], k.pos, spacing) || !clear(&out[..arcs], k.pos, 40.0 * km) {
            return;
        }
        let id = out.len() + 7000;
        out.push(Site { pos: walk(k.pos, k.inward, 14.0 * (hash01(id, 46) - 0.5) * km), setting: Setting::RiftAxis, axis: along, vigor: 0.7 + 0.5 * fed.min(1.0) });
        let shoulder = walk(k.pos, k.inward, (95.0 + 45.0 * hash01(id, 47)) * km);
        if giants.iter().all(|&g| (g - shoulder).length() > 260.0 * km) && clear(&out, shoulder, 40.0 * km) {
            giants.push(shoulder);
            out.push(Site { pos: shoulder, setting: Setting::RiftShoulder, axis: along, vigor: 1.0 });
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorldPipeline;
    use world_core::WorldParams;

    fn world() -> WorldSnapshot {
        WorldPipeline::new().generate(WorldParams::default())
    }

    #[test]
    fn plumes_leave_chains_that_grow_older_downstream() {
        let w = world();
        let all = &w.tectonics.plume_volcanoes;
        let plumes = Plumes::new(WorldSeed::from_str(&w.params.seed), w.params.tectonics.hotspot_count, 6371.0).plumes;
        let away_km = |v: &PlumeVolcano| 6371.0 * v.pos.dot(plumes[v.plume as usize].pos).clamp(-1.0, 1.0).acos();
        let mean = |low: f32, high: f32| {
            let far: Vec<f32> = all.iter().filter(|v| !v.flood && (low..high).contains(&v.idle_myr)).map(away_km).collect();
            (far.iter().sum::<f32>() / far.len().max(1) as f32, far.len())
        };
        let steps = [mean(0.0, 1.0), mean(4.0, 8.0), mean(15.0, 25.0), mean(40.0, 60.0)];
        println!("{} volcanoes of plumes; distance (km) & number by age: {steps:?}", all.len());
        assert!(steps[0].0 < 200.0 && steps.iter().all(|s| s.1 >= 3));
        assert!(steps.windows(2).all(|s| s[1].0 > 1.4 * s[0].0), "{steps:?}");
    }

    #[test]
    fn volcanoes_of_arcs_line_up_behind_trenches() {
        let w = world();
        let (mesh, tec) = (&w.plate_mesh, &w.plates);
        let arc: Vec<Site> = sites(&w).into_iter().filter(|s| s.setting == Setting::Arc).collect();
        let sinking = arc.iter().filter(|a| tec.subducting[mesh.nearest_cell(a.pos)]).count();
        // The front may stray over the next cell.
        assert!(sinking * 50 <= arc.len(), "{sinking} volcanoes on the plate that sinks");
        let mut gaps: Vec<f32> = Vec::new();
        for a in &arc {
            gaps.push(6371.0 * arc.iter().map(|b| (a.pos - b.pos).length()).filter(|&d| d > 0.0).fold(f32::MAX, f32::min));
        }
        gaps.sort_by(f32::total_cmp);
        let at = |q: f32| gaps[(q * (gaps.len() - 1) as f32) as usize];
        println!("{} volcanoes on arcs, nearest one at {:.0} / {:.0} / {:.0} km", arc.len(), at(0.1), at(0.5), at(0.9));
        assert!(arc.len() > 60);
        assert!(at(0.1) > 25.0 && at(0.5) < 85.0 && at(0.9) < 110.0);
    }
}
