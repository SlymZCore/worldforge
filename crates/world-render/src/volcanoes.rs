//! Shape of the volcanoes that [`world_sim::volcanism`] puts on the world.
//!
//! They are laid on the ground before erosion runs (see [`crate::terrain`]). Most are modest, some
//! have several summits, few are giants: sizes follow the measurements of composite volcanoes by
//! Grosse et al. (2009, 2014).

use rayon::prelude::*;
use std::f32::consts::TAU;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::WorldSeed;
use world_sim::volcanism::{hash01, sites, walk, Setting, Site};
use world_sim::WorldSnapshot;

/// Upper slope of a cone of ash & lava, ~31 degrees; it eases off exponentially below.
const CONE_SLOPE: f32 = 0.60;
/// Times the height of a cone falls by e between its summit & its foot.
const CONCAVITY: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolcanoKind {
    /// Steep cone of alternating ash & lava, above subduction zones and on the sides of rifts.
    Strato,
    /// Broad pile of fluid lava, above hotspots.
    Shield,
    /// Large volcano whose summit collapsed into its emptied magma chamber.
    Caldera,
    /// Swarm of small cones that each erupted once.
    CinderField,
    /// Coral ring left around a volcano that sank under a warm sea.
    Atoll,
    /// Drowned island whose top was planed off by the waves.
    Guyot,
}

/// Mouth of a volcano & the pile around it.
#[derive(Clone)]
struct Vent {
    pos: Vec3,
    /// Height above the ground around (m).
    height_m: f32,
    /// Radius of the base & of the crater, in radians.
    radius: f32,
    crater: f32,
    depth_m: f32,
}

/// Lava flow of the last centuries.
#[derive(Clone)]
struct Flow {
    from: Vec3,
    /// Unit vector along the ground.
    toward: Vec3,
    /// In radians.
    length: f32,
    half_width: f32,
}

#[derive(Clone)]
pub struct Volcano {
    pub pos: Vec3,
    pub kind: VolcanoKind,
    /// Nothing changes further than this, in radians.
    pub reach: f32,
    pub height_m: f32,
    /// 0 for a volcano in activity, 1 for an old one worn by rain.
    pub age: f32,
    /// Direction of the rift zones, where flanks crack open (unit vector on the ground).
    axis: Vec3,
    /// The first one is the main one.
    vents: Vec<Vent>,
    /// Small cones: position & half-width of the base, in radians.
    cones: Vec<(Vec3, f32)>,
    flows: Vec<Flow>,
    /// Side on which a flank slid away, leaving a horseshoe.
    scar: Option<Vec3>,
    crater_lake: bool,
    /// Radius of the planet (m).
    planet_m: f32,
}

/// Effect of the volcanoes around a point.
#[derive(Clone, Copy, Default)]
pub struct Volcanic {
    pub lift_m: f32,
    pub kind: Option<VolcanoKind>,
    /// Height on the volcano: 0 at the foot, 1 at the top.
    pub summit: f32,
    /// How deep the former relief lies buried under the volcano, in `[0, 1]`.
    pub buried: f32,
    /// Share of it that eruptions renew faster than rain can carve it, in `[0, 1]`.
    pub smooth: f32,
    /// Bare ash, in `[0, 1]`.
    pub fresh: f32,
    pub flow: f32,
    /// Rust-colored cinders of craters & small cones.
    pub cinder: f32,
    /// Floor of a crater, where water gathers instead of running off.
    pub basin: f32,
    pub lake: bool,
    /// Altitude imposed by a coral reef (m), if any.
    pub reef: Option<f32>,
}

/// Volcanoes of a world, where plate tectonics puts them.
#[derive(Clone)]
pub struct Volcanoes {
    pub list: Vec<Volcano>,
    /// Those that may be seen from somewhere in cell `i`: `near[offsets[i]..offsets[i + 1]]`.
    offsets: Vec<u32>,
    near: Vec<u32>,
}

impl Volcanoes {
    pub fn build(world: &WorldSnapshot) -> Self {
        let mesh = &world.mesh;
        let km = 1.0 / world.params.planet.radius_km; // radians per km
        // As in the drawing of rivers
        let valley = Noise3D::new(WorldSeed::from_str(&world.params.seed).stage_u64("lod_valley"));
        let sites = sites(world);
        let sites: Vec<Site> = sites.par_iter().map(|site| Site { pos: beside_rivers(world, &valley, site, km), ..*site }).collect();
        let made: Vec<(Volcano, Vec<usize>)> = sites.par_iter().enumerate().filter_map(|(id, site)| {
            let cell = mesh.nearest_cell(site.pos);
            if world.lakes.lake_at(cell).is_some() {
                return None;
            }
            let ground = world.elevation.elevation_m[cell];
            let warm = world.annual_climate.temperature_c[cell] > 18.0;
            let v = Volcano::new(world, id + 1, site, ground, warm, km)?;
            // Cells are less than 0.75 edge wide on each side of their center.
            let near = v.reach + 0.75 * mesh.avg_edge_rad;
            let (mut found, mut next) = (vec![cell], 0);
            while next < found.len() {
                for &nb in mesh.neighbors_of(found[next]) {
                    if (mesh.positions[nb as usize] - v.pos).length() < near && !found.contains(&(nb as usize)) {
                        found.push(nb as usize);
                    }
                }
                next += 1;
            }
            Some((v, found))
        }).collect();
        let mut near: Vec<(usize, u32)> = made.iter().zip(0..).flat_map(|((_, found), k)| found.iter().map(move |&c| (c, k))).collect();
        near.par_sort_unstable();
        let mut offsets = vec![0; mesh.cell_count() + 1];
        near.iter().for_each(|n| offsets[n.0 + 1] += 1);
        (1..offsets.len()).for_each(|i| offsets[i] += offsets[i - 1]);
        Self { list: made.into_iter().map(|m| m.0).collect(), offsets, near: near.into_iter().map(|n| n.1).collect() }
    }

    /// Craters that give off gases today: where they are, how wide (radians) & how strongly, in `[0, 1]`:
    /// a wisp of steam for most, a column of ash above a few.
    pub fn fuming(&self) -> Vec<(Vec3, f32, f32)> {
        (self.list.iter().enumerate())
            .filter(|(_, v)| v.age <= 0.0 && matches!(v.kind, VolcanoKind::Strato | VolcanoKind::Shield | VolcanoKind::Caldera))
            .map(|(id, v)| (v.pos, v.vents[0].crater, hash01(id, 401).powi(2)))
            .collect()
    }

    /// Volcanoes around `dir`. `nearest` is the mesh cell closest to it.
    pub fn sample(&self, noise: &Noise3D, dir: Vec3, nearest: usize, nyquist: f32) -> Volcanic {
        let mut out = Volcanic::default();
        for &k in &self.near[self.offsets[nearest] as usize..self.offsets[nearest + 1] as usize] {
            self.list[k as usize].shape(noise, dir, nyquist, &mut out);
        }
        out.buried = smoothstep(60.0, 480.0, out.lift_m);
        out.smooth *= out.buried;
        out
    }
}

/// Place closest to a site where no large river runs: lava would have pushed it aside.
fn beside_rivers(world: &WorldSnapshot, valley: &Noise3D, site: &Site, km: f32) -> Vec3 {
    if world.elevation.elevation_m[world.mesh.nearest_cell(site.pos)] <= 0.0 {
        return site.pos;
    }
    let river = |dir: Vec3| {
        let cell = world.mesh.nearest_cell(dir);
        let fine = [f64::from(dir.x), f64::from(dir.y), f64::from(dir.z)];
        let pixel = 0.3 * km;
        let r = world.rivers.sample_fine(&world.mesh, valley, dir, fine, cell, pixel, 0.85 / pixel, None, 0.0);
        r.corridor.max(r.firm).max(r.water)
    };
    let around = |at: Vec3, far: f32, n: usize| (0..n).map(move |k| walk(at, turned(at, site.axis, TAU * k as f32 / n as f32), far * km));
    let flooded = |at: Vec3| river(at) + around(at, 2.5, 6).chain(around(at, 5.0, 8)).map(river).sum::<f32>();
    let cost = |at: Vec3| flooded(at) + 0.04 * (at - site.pos).length() / km;
    std::iter::once(site.pos)
        .chain(around(site.pos, 6.0, 6))
        .chain(around(site.pos, 12.0, 8))
        .map(|at| (cost(at), at))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(site.pos, |best| best.1)
}

/// Unit vector on the ground at `at`, turned by `angle` from `axis`.
fn turned(at: Vec3, axis: Vec3, angle: f32) -> Vec3 {
    axis * angle.cos() + at.cross(axis) * angle.sin()
}

/// Cones scattered around `pos` along parallel cracks.
fn cones(id: usize, count: usize, pos: Vec3, axis: Vec3, inner: f32, outer: f32, spread: f32, km: f32) -> Vec<(Vec3, f32)> {
    let side = pos.cross(axis);
    (0..count)
        .map(|k| {
            let r = |s: u32| hash01(id, 100 + 7 * k as u32 + s);
            let along = (inner + (outer - inner) * r(0)) * if r(1) < 0.5 { -1.0 } else { 1.0 };
            let across = (r(2) - 0.5) * 2.0 * spread * outer;
            // Bases 500 to 1500 m wide
            ((pos + axis * along + side * across).normalize(), (0.25 + 0.5 * r(3) * r(3)) * km)
        })
        .collect()
}

impl Volcano {
    /// Volcano of a site whose ground stands at `ground` (m), if it is worth showing.
    fn new(world: &WorldSnapshot, id: usize, site: &Site, ground: f32, warm: bool, km: f32) -> Option<Self> {
        let r = |salt: u32| hash01(id, salt);
        let depth = (-ground).max(0.0);
        // Many small, few large
        let tail = -(1.0 - 0.985 * r(14)).ln();
        // Half of the volcanoes of an arc have been silent for long.
        let age = (1.6 * r(12) - 0.35).clamp(0.0, 1.0);
        let mut v = match site.setting {
            Setting::Arc | Setting::SecondRow => {
                let height = if ground > 0.0 {
                    // On fine cells the ground is already that of a mountain: few islands reach 3800 m, crests included.
                    let most = if world.rivers.coast.held > 0.0 { (3000.0 - ground).max(0.5 * ground) } else { 2900.0 };
                    ((480.0 + 620.0 * tail) * site.vigor * lerp(1.0, 0.8, age)).min(most.min(2900.0))
                } else {
                    // At sea they start from the bottom, and many never reach the air.
                    depth.min(4200.0) + (900.0 * tail * site.vigor).min(2300.0) - 450.0
                };
                if height < 300.0 {
                    return None;
                }
                let mut v = Self::massif(id, site, height, age, km);
                if r(15) < 0.13 && height > 700.0 && ground > 0.0 {
                    v.hollow_out((2.0 + 3.2 * r(11)) * km, r(13) < 0.55, km);
                }
                v
            }
            Setting::RiftShoulder => Self::massif(id, site, 1900.0 + 1900.0 * r(14), age, km),
            Setting::RiftAxis if ground > 30.0 && r(6) < 0.5 => {
                let mut v = Self::massif(id, site, 420.0 + 420.0 * r(14), age, km);
                v.vents.truncate(1);
                v.vents[0].radius *= 2.0;
                v.hollow_out((2.0 + 3.0 * r(11)) * km, r(13) < 0.3, km);
                v
            }
            Setting::RiftAxis | Setting::BackArc if ground > 30.0 => Self::cinder_field(id, site, age, km),
            Setting::RiftAxis | Setting::BackArc => return None,
            Setting::Plume(k) => {
                let made = &world.tectonics.plume_volcanoes[k as usize];
                let idle = made.idle_myr;
                let age = 1.0 - (-idle / 5.0).exp();
                if made.continental {
                    if idle > 45.0 {
                        return None;
                    }
                    if r(6) < 0.35 {
                        // Thick crust melts too & explodes: vast calderas, hardly any mountain (Yellowstone).
                        let mut v = Self::shield(id, site, 520.0 * site.vigor, (24.0 + 9.0 * r(16)) * km, age, km);
                        v.hollow_out((8.0 + 9.0 * r(11)) * km, r(13) < 0.4, km);
                        v.vents[0].depth_m = 260.0;
                        v
                    } else if r(6) < 0.70 {
                        Self::shield(id, site, (500.0 + 900.0 * r(14)) * site.vigor * lerp(1.0, 0.5, age), (15.0 + 13.0 * r(16)) * km, age, km)
                    } else {
                        Self::cinder_field(id, site, age, km)
                    }
                } else {
                    // Waves, rain & the sinking sea floor get the better of islands within ~10 Ma.
                    let above = (900.0 + 1900.0 * r(14)) * site.vigor * (-idle / 4.0).exp();
                    let broad = (22.0 + 14.0 * r(16)) * site.vigor * km;
                    if above > 260.0 {
                        let mut v = Self::shield(id, site, above + depth.min(4500.0), broad, age, km);
                        // Large islands are several volcanoes that grew into one another.
                        for n in 0..(r(23) * 3.2) as u32 {
                            let turn = if n == 0 { 0.0 } else { 2.6 } + 1.4 * (r(24 + n) - 0.5);
                            let pos = walk(site.pos, turned(site.pos, site.axis, turn), broad * lerp(0.55, 0.85, r(26 + n)));
                            let height_m = above * lerp(0.35, 0.9, r(31 + n)) + depth.min(4500.0);
                            v.vents.push(Vent { pos, height_m, radius: broad * lerp(0.6, 0.9, r(33 + n)), crater: 0.8 * km, depth_m: 90.0 });
                        }
                        v
                    } else if warm && depth > 0.0 && depth < 2600.0 {
                        let mut v = Self::shield(id, site, depth, (7.0 + 9.0 * r(16)) * km, 1.0, km);
                        v.kind = VolcanoKind::Atoll;
                        v
                    } else if depth > 900.0 {
                        let mut v = Self::shield(id, site, (depth - 500.0).min(2200.0), 0.8 * broad, 1.0, km);
                        v.kind = VolcanoKind::Guyot;
                        v
                    } else {
                        return None;
                    }
                }
            }
        };
        if matches!(v.kind, VolcanoKind::Atoll | VolcanoKind::Guyot) {
            (v.cones, v.flows, v.crater_lake) = (Vec::new(), Vec::new(), false);
        }
        let far = |p: Vec3, more: f32| (p - v.pos).length() + more;
        v.reach = (v.vents.iter().map(|w| far(w.pos, v.spread() * w.radius)))
            .chain(v.cones.iter().map(|c| far(c.0, 1.3 * c.1)))
            .chain(v.flows.iter().map(|f| far(f.from, 1.1 * f.length)))
            .fold(0.0, f32::max);
        Some(v)
    }

    /// Cone, alone or with others that grew when magma changed its way.
    fn massif(id: usize, site: &Site, height_m: f32, age: f32, km: f32) -> Self {
        let r = |salt: u32| hash01(id, salt);
        let vent = |pos: Vec3, height_m: f32, n: u32| Vent {
            pos,
            height_m,
            radius: CONCAVITY * 1.05 * height_m / CONE_SLOPE / 1000.0 * lerp(0.9, 1.25, r(60 + n)) * km,
            crater: (0.18 + 0.30 * r(70 + n)) * km,
            depth_m: 110.0,
        };
        let mut vents = vec![vent(site.pos, height_m, 0)];
        let more = if r(17) < 0.42 { 0 } else { 1 + (r(18) * r(18) * 4.0) as u32 };
        let apart = (1.0 + 1.1 * height_m / 1000.0).min(4.5) * km;
        for n in 1..=more {
            // Summits line up on the crack that feeds them.
            let place = apart * (n.div_ceil(2) as f32) * if n % 2 == 0 { -1.0 } else { 1.0 } * lerp(0.7, 1.2, r(20 + n));
            let at = (site.pos + site.axis * place + site.pos.cross(site.axis) * (0.7 * apart * (r(30 + n) - 0.5))).normalize();
            vents.push(vent(at, height_m * lerp(0.55, 0.95, r(50 + n)), n));
        }
        let radius = vents[0].radius;
        let mut v = Self {
            pos: site.pos,
            kind: VolcanoKind::Strato,
            reach: 0.0,
            height_m,
            age,
            axis: site.axis,
            vents,
            cones: cones(id, (r(10) * 6.0) as usize, site.pos, site.axis, 0.25 * radius, 0.8 * radius, 0.4, km),
            flows: Vec::new(),
            // Steep cones end up falling down: one in seven still shows it.
            scar: (r(19) < 0.14 && height_m > 700.0).then(|| turned(site.pos, site.axis, TAU * r(29))),
            crater_lake: r(13) < 0.2,
            planet_m: 1000.0 / km,
        };
        v.erupt(id, 4.0 * r(22), radius * 0.75, 0.22 * km, false);
        v
    }

    fn shield(id: usize, site: &Site, height_m: f32, radius: f32, age: f32, km: f32) -> Self {
        let r = |salt: u32| hash01(id, salt);
        let mut v = Self {
            pos: site.pos,
            kind: VolcanoKind::Shield,
            reach: 0.0,
            height_m,
            age,
            axis: site.axis,
            vents: vec![Vent { pos: site.pos, height_m, radius, crater: (1.0 + 1.5 * r(11)) * km, depth_m: 130.0 }],
            cones: cones(id, 8 + (r(10) * 16.0) as usize, site.pos, site.axis, 0.12 * radius, 0.75 * radius, 0.08, km),
            flows: Vec::new(),
            scar: (r(19) < 0.25).then(|| turned(site.pos, site.axis, 0.25 * TAU * if r(29) < 0.5 { 1.0 } else { -1.0 })),
            crater_lake: false,
            planet_m: 1000.0 / km,
        };
        v.erupt(id, 4.0 + 8.0 * r(22), 0.65 * radius, 0.35 * km, true);
        v
    }

    fn cinder_field(id: usize, site: &Site, age: f32, km: f32) -> Self {
        let r = |salt: u32| hash01(id, salt);
        let radius = (9.0 + 9.0 * r(16)) * km;
        let mut v = Self::shield(id, site, 0.0, radius, age, km);
        v.kind = VolcanoKind::CinderField;
        v.vents.clear();
        v.scar = None;
        v.height_m = 100.0;
        v.cones = cones(id, 10 + (r(10) * 22.0) as usize, site.pos, site.axis, 0.0, 0.85 * radius, 0.35, km);
        v.flows.clear();
        for n in 0..v.cones.len().min(3) {
            v.flows.push(Flow { from: v.cones[n].0, toward: turned(site.pos, site.axis, TAU * r(80 + n as u32)), length: (2.0 + 5.0 * r(90 + n as u32)) * km, half_width: 0.35 * km });
        }
        v
    }

    /// Flows of the last eruptions, if any: from the summit or from cracks on the flanks.
    fn erupt(&mut self, id: usize, count: f32, length: f32, half_width: f32, cracks: bool) {
        if self.age > 0.35 {
            return;
        }
        let crater = self.vents[0].crater;
        for n in 0..count as u32 {
            let r = |salt: u32| hash01(id, 300 + 10 * n + salt);
            let toward = turned(self.pos, self.axis, TAU * r(0));
            let from = if cracks {
                let far = (0.05 + 0.5 * r(1)) * self.vents[0].radius * if r(2) < 0.5 { 1.0 } else { -1.0 };
                walk(self.pos, self.axis, far)
            } else {
                walk(self.pos, toward, crater * lerp(0.9, 4.0, r(1)))
            };
            // Downhill from there
            let down = from - self.pos;
            let toward = (down * (0.8 / down.length().max(1e-9)) + toward).normalize();
            let toward = (toward - from * from.dot(toward)).normalize();
            self.flows.push(Flow { from, toward, length: length * lerp(0.35, 1.0, r(3)), half_width: half_width * lerp(0.6, 1.5, r(4)) });
        }
    }

    /// The summit falls into the emptied magma chamber.
    fn hollow_out(&mut self, crater: f32, lake: bool, km: f32) {
        self.kind = VolcanoKind::Caldera;
        self.scar = None;
        self.crater_lake = lake;
        self.vents.truncate(1);
        let main = &mut self.vents[0];
        main.crater = crater.min(0.6 * main.radius);
        main.depth_m = 60.0 + 0.28 * main.height_m.min(1800.0);
        self.flows.clear();
        let (crater, wall) = (main.crater, main.depth_m);
        // Eruptions go on inside: a new cone grows on the floor.
        self.cones.retain(|c| (c.0 - self.pos).length() > 1.2 * crater);
        self.cones.push(((self.pos + self.axis * (0.25 * crater)).normalize(), (3.0 * wall / 1000.0 * km).min(0.32 * crater)));
    }

    fn shape(&self, noise: &Noise3D, dir: Vec3, nyquist: f32, out: &mut Volcanic) {
        let away = dir - self.pos;
        let d = away.length();
        if d >= self.reach {
            return;
        }
        let base = self.vents.first().map_or(self.reach, |v| v.radius);
        let wobble = noise.fbm_band(dir + Vec3::new(4.4, 7.1, 2.2), 4, 1.3 / base, 2.1, 0.5, nyquist);
        if self.kind == VolcanoKind::Atoll {
            // A ring of coral barely above the waves around a shallow lagoon.
            let x = d / base * (1.0 + 0.30 * wobble);
            if x < 1.0 {
                out.kind = Some(self.kind);
            }
            let ring = 1.0 - ((x - 0.72).abs() / 0.13).min(1.0);
            let gaps = smoothstep(-0.18, 0.02, noise.fbm_band(dir + Vec3::new(1.2, 3.4, 9.9), 3, 5.0 / base, 2.1, 0.5, nyquist));
            if x < 0.72 {
                out.reef = Some(lerp(-32.0, 5.0 * gaps - 2.0, smoothstep(0.0, 0.6, ring)));
            } else if x < 1.0 {
                out.reef = Some(lerp(-self.height_m, 5.0 * gaps - 2.0, smoothstep(0.0, 1.0, ((1.0 - x) / 0.28).min(1.0)).powi(3)));
            }
            return;
        }

        // Summits merge smoothly: norm of their heights.
        let order = if self.kind == VolcanoKind::Shield { 8 } else { 4 };
        let mut sum = 0.0;
        for (n, vent) in self.vents.iter().enumerate() {
            let h = self.pile(noise, vent, n, dir, wobble, nyquist, out);
            sum += h.powi(order);
        }
        let mut h = sum.powf(1.0 / order as f32);
        if let Some(open) = self.scar {
            // The slide left a hollow that widens downhill, between two steep walls.
            let main = &self.vents[0];
            let (along, side) = (away.dot(open) / main.radius, away.dot(self.pos.cross(open)).abs() / main.radius);
            let half = 0.05 + 0.30 * (along + 0.05).max(0.0) + 0.03 * wobble;
            let cut = (1.0 - smoothstep(0.75, 1.1, side / half)) * smoothstep(-0.05, 0.0, along) * (1.0 - smoothstep(0.25, 0.65, along));
            h *= 1.0 - 0.42 * cut;
        }
        let summit = (h / self.height_m.max(1.0)).clamp(0.0, 1.0);
        let young = 1.0 - smoothstep(0.05, 0.35, self.age);
        if self.kind != VolcanoKind::CinderField && h > 0.0 {
            out.summit = out.summit.max(summit);
            // Ash keeps plants away near the mouth of steep volcanoes that still erupt.
            if self.kind == VolcanoKind::Strato {
                out.fresh = out.fresh.max(young * smoothstep(0.50, 0.88, summit + 0.25 * wobble));
            }
        }

        for f in &self.flows {
            let from = dir - f.from;
            let t = from.dot(f.toward) / f.length;
            if !(-0.05..1.0).contains(&t) {
                continue;
            }
            // Lava winds down & spreads as the slope eases.
            let bend = noise.fbm_band(f.from * 311.0 + f.toward * (4.0 * t), 3, 1.0, 2.1, 0.5, 1e9) * 0.45 * t.max(0.0) * f.length;
            let ragged = 1.0 + 0.9 * noise.fbm_band(dir, 3, 0.5 / f.half_width, 2.1, 0.5, nyquist);
            let half = f.half_width * (0.55 + 1.1 * t.max(0.0)) * (1.0 - t.max(0.0).powi(6)).sqrt() * ragged;
            let side = (from.dot(f.from.cross(f.toward)) - bend).abs();
            // Flows thinner than a pixel fade instead of breaking into dots.
            let seen = (2.0 * f.half_width * nyquist).min(1.0);
            let lava = (1.0 - smoothstep(0.7, 1.0, side / half.max(1e-9))) * smoothstep(-0.05, 0.0, t) * seen;
            out.flow = out.flow.max(young * lava);
            h += 14.0 * lava;
        }
        for &(at, half) in &self.cones {
            // Cones smaller than a few pixels would only be noise.
            if half * nyquist < 3.0 {
                continue;
            }
            let c = (dir - at).length() / half * (1.0 + 0.25 * wobble);
            if c < 1.0 {
                // Height 0.16 times the width, crater 0.4 times as wide as the base
                let top = 0.32 * half * self.planet_m;
                let cone = ((1.0 - c) / 0.6).min(1.0) - if c < 0.34 { 0.35 * (1.0 - (c / 0.34).powi(2)) } else { 0.0 };
                h += cone * top;
                // Grass & trees soon cover them.
                out.cinder = out.cinder.max(smoothstep(0.0, 0.4, 1.0 - c) * (0.15 + 0.85 * young));
                out.basin *= 1.0 - smoothstep(0.0, 0.15, 1.0 - c);
            }
        }
        if h > out.lift_m {
            out.lift_m = h;
            out.smooth = 1.0 - 0.75 * self.age;
            if h > 40.0 || out.kind.is_none() {
                out.kind = Some(self.kind);
            }
        }
    }

    /// How far lobes may reach, in radii of the base.
    fn spread(&self) -> f32 {
        if self.kind == VolcanoKind::Shield { 1.66 } else { 1.4 }
    }

    /// Height of the pile around one vent (m).
    fn pile(&self, noise: &Noise3D, vent: &Vent, n: usize, dir: Vec3, wobble: f32, nyquist: f32, out: &mut Volcanic) -> f32 {
        let away = dir - vent.pos;
        let d = away.length();
        if d >= self.spread() * vent.radius {
            return 0.0;
        }
        // Seen from the summit, noise that changes slowly along a flank follows the way lava runs.
        let outward = away * (1.0 / d.max(1e-9));
        let detail = (d * nyquist * 0.12).max(1.0);
        let wander = dir * (2.4 / vent.radius) + vent.pos * 97.0;
        let lobes = noise.fbm_band(outward * 0.9 + wander, 2, 1.0, 2.1, 0.5, detail);
        // The summit is well-centered, the foot spreads in lobes between the hills.
        let mut x = d / vent.radius;
        let stretch = if self.kind == VolcanoKind::Shield { 0.6 * lobes + 0.55 * wobble } else { 0.45 * lobes + 0.25 * wobble };
        // `spread` counts on this limit.
        x *= 1.0 + smoothstep(0.05, 0.5, x) * stretch.max(-0.28);
        if self.kind == VolcanoKind::Shield {
            // Lava comes out along two cracks: the shield stretches that way.
            let along = outward.dot(self.axis);
            x *= 1.22 - 0.38 * along * along;
        }
        if x >= 1.0 {
            return 0.0;
        }
        let round = matches!(self.kind, VolcanoKind::Shield | VolcanoKind::Guyot) || (self.kind == VolcanoKind::Caldera && vent.crater > 0.3 * vent.radius);
        let flank = |x: f32| -> f32 {
            if self.kind == VolcanoKind::Guyot {
                smoothstep(0.0, 1.0, ((1.0 - x) / 0.55).min(1.0))
            } else if round {
                (1.0 - x * x).powf(1.8)
            } else {
                // Exponential profile, brought to zero at the foot without a break of slope
                let foot = (-CONCAVITY).exp();
                ((-CONCAVITY * x).exp() - foot * (1.0 + CONCAVITY * (1.0 - x) * x * x)) / (1.0 - foot)
            }
        };
        let mut h = flank(x) * vent.height_m;
        if self.kind == VolcanoKind::Guyot {
            return h;
        }
        let rim = vent.crater / vent.radius;
        // Rain cuts ravines that radiate from the summit; between them, triangles of the old slope
        // remain. A volcano that no longer erupts does not heal.
        let mid = smoothstep(rim, rim + 0.10, x) * (1.0 - smoothstep(0.55, 1.0, x));
        let ravine = 1.0 - (3.2 * noise.fbm_band(outward * 2.3 + wander, 3, 1.0, 2.1, 0.45, detail).abs()).min(1.0);
        // Some sides are cut deep, others are still whole; fluid lava lets rain sink in for long.
        let side = smoothstep(-0.22, 0.25, noise.fbm_band(outward * 1.1 + vent.pos * 53.0, 2, 1.0, 2.1, 0.5, detail));
        let new = if self.kind == VolcanoKind::Shield { 0.015 } else { 0.07 };
        h *= 1.0 - mid * lerp(new, 0.40, self.age) * lerp(0.25, 1.0, side) * ravine * ravine + mid * 0.15 * lobes;
        if x < rim {
            let t = x / rim;
            let top = flank(rim) * vent.height_m;
            // Steep walls around a flat floor; old craters are worn down & filled.
            let depth = vent.depth_m * if self.kind == VolcanoKind::Strato { 1.0 - self.age } else { 1.0 };
            h = top - depth * (1.0 - smoothstep(0.70, 0.96, t));
            if n == 0 && depth > 40.0 {
                out.basin = out.basin.max(1.0 - smoothstep(0.55, 0.72, t));
                out.lake |= self.crater_lake && t < 0.55;
            }
            if self.kind == VolcanoKind::Strato {
                out.cinder = out.cinder.max((1.0 - 2.5 * self.age).max(0.0) * smoothstep(0.7, 1.0, t));
            }
        }
        h.max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_core::WorldParams;
    use world_sim::WorldPipeline;

    #[test]
    fn most_volcanoes_are_modest_and_a_few_are_giants() {
        let w = WorldPipeline::new().generate(WorldParams::default());
        let all = Volcanoes::build(&w);
        for v in &all.list {
            let (lat, lon) = v.pos.to_lat_lon();
            let ground = w.elevation.elevation_m[w.mesh.nearest_cell(v.pos)];
            println!("{:?} {:.2} {:.2} ground {ground:.0} height {:.0} age {:.2} vents {} reach {:.0} km", v.kind, lat.to_degrees(), lon.to_degrees(), v.height_m, v.age, v.vents.len(), v.reach * 6371.0);
        }
        let on_land = |v: &&Volcano| w.elevation.elevation_m[w.mesh.nearest_cell(v.pos)] > 0.0;
        let mut heights: Vec<f32> = all.list.iter().filter(on_land).filter(|v| v.kind == VolcanoKind::Strato).map(|v| v.height_m).collect();
        heights.sort_by(f32::total_cmp);
        let at = |q: f32| heights[(q * (heights.len() - 1) as f32) as usize];
        assert!(heights.len() > 20);
        assert!((500.0..1300.0).contains(&at(0.5)), "Median height {:.0} m", at(0.5));
        assert!(at(1.0) > 1.6 * at(0.5));
        // Each cell knows all those around.
        let near = |c: usize, v: &Volcano| (w.mesh.positions[c] - v.pos).length() < v.reach + 0.75 * w.mesh.avg_edge_rad || w.mesh.nearest_cell(v.pos) == c;
        for c in (0..w.mesh.cell_count()).step_by(7) {
            let plain: Vec<u32> = (0..).zip(&all.list).filter(|(_, v)| near(c, v)).map(|(k, _)| k).collect();
            assert_eq!(plain, all.near[all.offsets[c] as usize..all.offsets[c + 1] as usize]);
        }
        // Beyond its reach a volcano must leave the ground alone.
        let noise = Noise3D::new(7);
        for v in &all.list {
            let edge = walk(v.pos, v.axis, 0.999 * v.reach);
            let mut out = Volcanic::default();
            v.shape(&noise, edge, 1e5, &mut out);
            assert!(out.lift_m < 40.0, "{:?} ends with a step of {:.0} m", v.kind, out.lift_m);
        }
    }
}
