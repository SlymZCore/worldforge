//! `planetgen`-Inspired Multi-Core Geophysical & Worldbuilding Engine (`rayon`)
//!
//! Combines:
//! - Weighted Power-Diagram Tectonic Plates with Passive-Margin Crust Tilt (`El1xio/planetgen`)
//! - Voronoi Micro-Terrane Continental Accretion for exact or free continent counts
//! - Cortial et al. (2019) Subduction Trenches, Volcanic Cordilleras, Suture Fold-Belts & Tibetan Plateaus
//! - Carved Faults, En-Échelon Rifts, Terraced Canyons, Calanques/Fjords & Volcanic Cones
//! - Multi-Cycle Implicit FastScape Stream Power Law Erosion + Priority-Flood Glacial/Tectonic Lakes
//! - 2D Atmospheric Vapor Advection (Trade Winds, Westerlies, Polar Easterlies, Hadley Arid Belt)
//! - Full Manual Map Sculpting (Land, Sea, Mountain, Canyon, Flatten, Erase) with Undo History + Fantasy Regions & Sky Islands

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::time::Instant;

use rayon::prelude::*;

use crate::model::{
    CellProbe, FantasyRegion, PlacedWonder, PlateSummary, WonderKind, WorldDataSheet, WorldParams, BIOME_NAMES,
};
use crate::noise::{SeededRng, Simplex2D};

#[derive(Clone, Debug)]
pub struct TectonicPlate {
    pub id: usize,
    pub x: f32,
    pub y: f32,
    pub weight: f32,
    pub vx: f32,
    pub vy: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
    pub density: f32,
    pub is_continental: bool,
    pub area_pct: f32,
}

#[derive(Clone, Debug)]
struct CrustTerrane {
    x0: f32,
    y0: f32,
    x: f32,
    y: f32,
    weight: f32,
    plate_id: usize,
    continent_group: i32,
    crust_thickness: f32,
    is_border: bool,
    neighbors: Vec<usize>,
}

#[derive(Copy, Clone, PartialEq)]
struct HeapNode {
    prio: f32,
    idx: usize,
}

impl Eq for HeapNode {}

impl Ord for HeapNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .prio
            .partial_cmp(&self.prio)
            .unwrap_or(Ordering::Equal)
            .then_with(|| other.idx.cmp(&self.idx))
    }
}

impl PartialOrd for HeapNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone)]
struct EditSnapshot {
    sculpt: Vec<f32>,
    reg_mask: Vec<u8>,
    reg_str: Vec<f32>,
}

pub struct WorldGenerator {
    pub width: usize,
    pub height: usize,
    pub sea_level: f32,

    pub elevation: Vec<f32>,
    pub slope: Vec<f32>,
    pub water_surface: Vec<f32>,
    pub is_ocean: Vec<u8>,
    pub is_lake: Vec<u8>,
    pub ice_cover: Vec<f32>, // [0..1] fractured sea-ice floes & land glaciers!
    pub reef_mask: Vec<f32>, // [0..1] coral reefs & turquoise lagoons
    pub river_flow: Vec<f32>,
    pub drainage_area: Vec<f32>,
    pub temperature: Vec<f32>, // Normalized [0..1] AND real °C mapped via params
    pub temp_celsius: Vec<f32>,
    pub moisture: Vec<f32>,
    pub wind_u: Vec<f32>,
    pub wind_v: Vec<f32>,
    pub erosion_wear: Vec<f32>,
    pub sediment: Vec<f32>,
    pub biomes: Vec<u8>,
    pub plate_id: Vec<u8>,
    pub tectonic_stress: Vec<f32>,
    pub wonder_mask: Vec<u8>,
    pub wonder_power: Vec<f32>,

    pub sky_island_mask: Vec<u8>,
    pub sky_island_elev: Vec<f32>,
    pub sky_shadow: Vec<f32>,

    pub user_sculpt: Vec<f32>,
    pub fantasy_region_mask: Vec<u8>,
    pub fantasy_region_strength: Vec<f32>,
    undo_stack: Vec<EditSnapshot>,

    pub plates: Vec<TectonicPlate>,
    terranes: Vec<CrustTerrane>,
}

impl WorldGenerator {
    pub fn new(width: usize, height: usize) -> Self {
        let size = width * height;
        Self {
            width,
            height,
            sea_level: 0.45,
            elevation: vec![0.0; size],
            slope: vec![0.0; size],
            water_surface: vec![0.0; size],
            is_ocean: vec![0; size],
            is_lake: vec![0; size],
            ice_cover: vec![0.0; size],
            reef_mask: vec![0.0; size],
            river_flow: vec![0.0; size],
            drainage_area: vec![0.0; size],
            temperature: vec![0.5; size],
            temp_celsius: vec![15.0; size],
            moisture: vec![0.5; size],
            wind_u: vec![0.0; size],
            wind_v: vec![0.0; size],
            erosion_wear: vec![0.0; size],
            sediment: vec![0.0; size],
            biomes: vec![0; size],
            plate_id: vec![0; size],
            tectonic_stress: vec![0.0; size],
            wonder_mask: vec![0; size],
            wonder_power: vec![0.0; size],
            sky_island_mask: vec![0; size],
            sky_island_elev: vec![0.0; size],
            sky_shadow: vec![0.0; size],
            user_sculpt: vec![0.0; size],
            fantasy_region_mask: vec![0; size],
            fantasy_region_strength: vec![0.0; size],
            undo_stack: Vec::new(),
            plates: Vec::new(),
            terranes: Vec::new(),
        }
    }

    pub fn clone_for_export(&self, new_w: usize, new_h: usize) -> Self {
        let mut copy = Self::new(self.width, self.height);
        copy.user_sculpt = self.user_sculpt.clone();
        copy.fantasy_region_mask = self.fantasy_region_mask.clone();
        copy.fantasy_region_strength = self.fantasy_region_strength.clone();
        copy.resize(new_w, new_h);
        copy
    }

    pub fn resize(&mut self, new_w: usize, new_h: usize) {
        if self.width == new_w && self.height == new_h {
            return;
        }
        let old_w = self.width;
        let old_h = self.height;
        let old_sculpt = self.user_sculpt.clone();
        let old_rm = self.fantasy_region_mask.clone();
        let old_rs = self.fantasy_region_strength.clone();

        *self = Self::new(new_w, new_h);

        for y in 0..new_h {
            let sy = ((y * old_h) / new_h).min(old_h - 1);
            for x in 0..new_w {
                let sx = ((x * old_w) / new_w).min(old_w - 1);
                let dst = y * new_w + x;
                let src = sy * old_w + sx;
                self.user_sculpt[dst] = old_sculpt[src];
                self.fantasy_region_mask[dst] = old_rm[src];
                self.fantasy_region_strength[dst] = old_rs[src];
            }
        }
    }

    pub fn push_undo(&mut self) {
        if self.undo_stack.len() >= 18 {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(EditSnapshot {
            sculpt: self.user_sculpt.clone(),
            reg_mask: self.fantasy_region_mask.clone(),
            reg_str: self.fantasy_region_strength.clone(),
        });
    }

    pub fn undo(&mut self) -> bool {
        if let Some(snap) = self.undo_stack.pop() {
            if snap.sculpt.len() == self.user_sculpt.len() {
                self.user_sculpt = snap.sculpt;
                self.fantasy_region_mask = snap.reg_mask;
                self.fantasy_region_strength = snap.reg_str;
                return true;
            }
        }
        false
    }

    pub fn clear_sculpt(&mut self) {
        self.push_undo();
        self.user_sculpt.fill(0.0);
    }

    pub fn clear_fantasy_regions(&mut self) {
        self.push_undo();
        self.fantasy_region_mask.fill(0);
        self.fantasy_region_strength.fill(0.0);
    }

    pub fn apply_sculpt_stroke(
        &mut self,
        points: &[(f32, f32)],
        radius_norm: f32,
        strength: f32,
        hardness: f32,
        mode: &str,
    ) {
        let w = self.width;
        let h = self.height;
        let r_px = (radius_norm * (w.min(h) as f32)).max(2.0);
        let r_sq = r_px * r_px;
        let exp_pow = (2.2 - hardness * 1.6).max(0.45);
        let noise = Simplex2D::new("manual_sculpt_detail");

        for &(nx, ny) in points {
            let cx = nx * w as f32;
            let cy = ny * h as f32;
            let x0 = ((cx - r_px).floor() as isize).max(0) as usize;
            let x1 = ((cx + r_px).ceil() as usize).min(w - 1);
            let y0 = ((cy - r_px).floor() as isize).max(0) as usize;
            let y1 = ((cy + r_px).ceil() as usize).min(h - 1);

            for y in y0..=y1 {
                for x in x0..=x1 {
                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    let d_sq = dx * dx + dy * dy;
                    if d_sq > r_sq {
                        continue;
                    }
                    let dist_n = d_sq.sqrt() / r_px;
                    let falloff = (1.0 - dist_n).powf(exp_pow);
                    let idx = y * w + x;

                    match mode {
                        "erase" => {
                            self.user_sculpt[idx] *= 1.0 - falloff * 0.55;
                            if self.user_sculpt[idx].abs() < 0.002 {
                                self.user_sculpt[idx] = 0.0;
                            }
                        }
                        "land" => {
                            self.user_sculpt[idx] = (self.user_sculpt[idx] + falloff * strength * 0.11).min(0.68);
                        }
                        "ocean" => {
                            self.user_sculpt[idx] = (self.user_sculpt[idx] - falloff * strength * 0.11).max(-0.68);
                        }
                        "mountain" => {
                            let ridge = noise.ridged((x as f32 / h as f32) * 14.0, (y as f32 / h as f32) * 14.0, 3, 0.55, 2.1);
                            let delta = falloff * strength * (0.09 + ridge * 0.15);
                            self.user_sculpt[idx] = (self.user_sculpt[idx] + delta).min(0.98);
                        }
                        "canyon" => {
                            // Carves narrow steep tectonic rift / canyon gorge!
                            let gorge = (1.0 - dist_n).powf(2.4);
                            self.user_sculpt[idx] = (self.user_sculpt[idx] - gorge * strength * 0.16).max(-0.55);
                        }
                        "flatten" => {
                            // Gently relaxes relief toward lowland plain (+150m above sea)
                            let target_delta = (self.sea_level + 0.025) - self.elevation[idx];
                            self.user_sculpt[idx] = (self.user_sculpt[idx] + target_delta * falloff * strength * 0.25).clamp(-0.6, 0.6);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    pub fn apply_fantasy_stroke(&mut self, points: &[(f32, f32)], radius_norm: f32, region_code: u8) {
        let w = self.width;
        let h = self.height;
        let r_px = (radius_norm * (w.min(h) as f32)).max(2.0);
        let outer = r_px * 1.28;
        let noise = Simplex2D::new("fantasy_brush_organic");

        for &(nx, ny) in points {
            let cx = nx * w as f32;
            let cy = ny * h as f32;
            let x0 = ((cx - outer).floor() as isize).max(0) as usize;
            let x1 = ((cx + outer).ceil() as usize).min(w - 1);
            let y0 = ((cy - outer).floor() as isize).max(0) as usize;
            let y1 = ((cy + outer).ceil() as usize).min(h - 1);

            for y in y0..=y1 {
                for x in x0..=x1 {
                    let dist = (x as f32 - cx).hypot(y as f32 - cy);
                    let jitter = noise.fbm((x as f32 / w as f32) * 16.0, (y as f32 / h as f32) * 16.0, 3, 0.55, 2.0) * 0.28;
                    let eff = dist / (r_px * (1.0 + jitter));
                    if eff > 1.0 {
                        continue;
                    }
                    let idx = y * w + x;
                    let falloff = ((1.0 - eff) * 1.8).clamp(0.0, 1.0);
                    if region_code == 0 {
                        self.fantasy_region_strength[idx] = (self.fantasy_region_strength[idx] - falloff * 0.65).max(0.0);
                        if self.fantasy_region_strength[idx] < 0.05 {
                            self.fantasy_region_mask[idx] = 0;
                            self.fantasy_region_strength[idx] = 0.0;
                        }
                    } else {
                        self.fantasy_region_mask[idx] = region_code;
                        self.fantasy_region_strength[idx] = self.fantasy_region_strength[idx].max(falloff).min(1.0);
                    }
                }
            }
        }
    }

    #[inline]
    fn cortial_subduction_profile(d: f32, d_peak: f32, d_max: f32) -> f32 {
        if d <= 0.0 || d >= d_max {
            return 0.0;
        }
        if d < d_peak {
            let t = d / d_peak;
            t * t * (3.0 - 2.0 * t)
        } else {
            let t = (d - d_peak) / (d_max - d_peak);
            let s = 1.0 - t;
            s * s * (3.0 - 2.0 * s)
        }
    }

    fn build_lithosphere(&mut self, params: &WorldParams, age_norm: f32, rng: &mut SeededRng) {
        let aspect = self.width as f32 / self.height as f32;
        self.plates.clear();
        self.terranes.clear();

        let p_count = params.plate_count.clamp(4, 24);
        let p_cols = ((p_count as f32 * aspect).sqrt().ceil() as usize).max(2);
        let p_rows = ((p_count + p_cols - 1) / p_cols).max(2);

        // 1. Weighted Power-Diagram Plates with Passive-Margin Crust Tilt (planetgen tectonics.rs!)
        for i in 0..p_count {
            let gx = i % p_cols;
            let gy = i / p_cols;
            let x0 = ((gx as f32 + 0.14 + rng.next_f32() * 0.72) / p_cols as f32) * aspect;
            let y0 = (gy as f32 + 0.14 + rng.next_f32() * 0.72) / p_rows as f32;

            // Skewed power-diagram weights: large major plates alongside smaller micro-plates!
            let u = rng.next_f32();
            let weight = 0.055 * u * u - 0.008;

            let ang = rng.next_f32() * std::f32::consts::TAU;
            let spd = 0.40 + rng.next_f32() * 0.95;
            let vx = ang.cos() * spd;
            let vy = ang.sin() * spd;

            let tilt_ang = rng.next_f32() * std::f32::consts::TAU;
            let tilt_mag = rng.next_f32() * 5.2;

            let px = (x0 + vx * (age_norm - 0.30) * 0.18).clamp(0.04, aspect - 0.04);
            let py = (y0 + vy * (age_norm - 0.30) * 0.18).clamp(0.04, 0.96);

            self.plates.push(TectonicPlate {
                id: i,
                x: px,
                y: py,
                weight,
                vx,
                vy,
                tilt_x: tilt_ang.cos() * tilt_mag,
                tilt_y: tilt_ang.sin() * tilt_mag,
                density: 2.95 + rng.next_f32() * 0.15,
                is_continental: false,
                area_pct: 0.0,
            });
        }

        // 2. ~160 Crustal Voronoi Micro-Terranes assigned via Weighted Power Distance
        let num_terranes = 160usize;
        let t_cols = ((num_terranes as f32 * aspect).sqrt().ceil() as usize).max(4);
        let t_rows = ((num_terranes + t_cols - 1) / t_cols).max(4);

        for gy in 0..t_rows {
            for gx in 0..t_cols {
                let tx = ((gx as f32 + 0.12 + rng.next_f32() * 0.76) / t_cols as f32) * aspect;
                let ty = (gy as f32 + 0.12 + rng.next_f32() * 0.76) / t_rows as f32;

                let mut best_p = 0;
                let mut min_power = f32::INFINITY;
                for p in &self.plates {
                    let d_sq = (tx - p.x).powi(2) + (ty - p.y).powi(2) - p.weight;
                    if d_sq < min_power {
                        min_power = d_sq;
                        best_p = p.id;
                    }
                }

                let is_border = tx < 0.08 * aspect || tx > 0.92 * aspect || ty < 0.08 || ty > 0.92;
                let t_u = rng.next_f32();

                self.terranes.push(CrustTerrane {
                    x0: tx,
                    y0: ty,
                    x: tx,
                    y: ty,
                    weight: 0.0025 * t_u,
                    plate_id: best_p,
                    continent_group: -1,
                    crust_thickness: 7.2 + rng.next_f32() * 2.4,
                    is_border,
                    neighbors: Vec::new(),
                });
            }
        }

        let max_nb_dist = (aspect / t_cols as f32) * 1.78;
        let t_len = self.terranes.len();
        for i in 0..t_len {
            for j in (i + 1)..t_len {
                let d = (self.terranes[i].x - self.terranes[j].x).hypot(self.terranes[i].y - self.terranes[j].y);
                if d <= max_nb_dist {
                    self.terranes[i].neighbors.push(j);
                    self.terranes[j].neighbors.push(i);
                }
            }
        }

        if params.continent_count == 0 {
            return;
        }

        // 3. Continental Accretion (Exact N continents 1..=7, OR 99 = Free `planetgen` plate-driven continents!)
        let desired_land_ratio = params.continents_share.clamp(0.10, 0.80);

        if params.continent_count >= 99 {
            // Pure `planetgen` Plate-Driven Continental Assignment with Passive-Margin Tilt!
            let mut order: Vec<usize> = (0..p_count).collect();
            for i in (1..p_count).rev() {
                let j = rng.next_usize(i + 1);
                order.swap(i, j);
            }
            let total_t = t_len as f32;
            let mut covered = 0.0f32;
            for &pid in &order {
                let p_terranes: Vec<usize> = self
                    .terranes
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.plate_id == pid && !t.is_border)
                    .map(|(idx, _)| idx)
                    .collect();
                if p_terranes.is_empty() {
                    continue;
                }
                if covered < desired_land_ratio * 1.15 {
                    let pl = &self.plates[pid];
                    for &tid in &p_terranes {
                        let t = &mut self.terranes[tid];
                        // Passive margin tilt: one side of plate is thick continental craton, opposite side slopes into passive ocean!
                        let tilt_bias = (t.x - pl.x) * pl.tilt_x + (t.y - pl.y) * pl.tilt_y;
                        if tilt_bias > -0.45 {
                            t.continent_group = pid as i32;
                            t.crust_thickness = (33.5 + tilt_bias * 5.0 + rng.next_f32() * 5.5).clamp(24.0, 43.0);
                        }
                    }
                    covered += p_terranes.len() as f32 / total_t;
                }
            }
        } else {
            // Exact N Continents accreted along structural tectonic axes
            let total_target = ((t_len as f32 * desired_land_ratio).round() as usize).max(params.continent_count * 3);
            let interior: Vec<usize> = self
                .terranes
                .iter()
                .enumerate()
                .filter(|(_, t)| !t.is_border)
                .map(|(i, _)| i)
                .collect();

            if !interior.is_empty() {
                let mut seeds = Vec::with_capacity(params.continent_count);
                seeds.push(interior[rng.next_usize(interior.len())]);

                while seeds.len() < params.continent_count {
                    let mut best_id = None;
                    let mut best_score = -1.0f32;
                    for &cand in &interior {
                        if seeds.contains(&cand) {
                            continue;
                        }
                        let mut min_dist = f32::INFINITY;
                        for &s_id in &seeds {
                            let d = (self.terranes[cand].x - self.terranes[s_id].x)
                                .hypot(self.terranes[cand].y - self.terranes[s_id].y);
                            if d < min_dist {
                                min_dist = d;
                            }
                        }
                        let score = min_dist * (0.82 + rng.next_f32() * 0.36);
                        if score > best_score {
                            best_score = score;
                            best_id = Some(cand);
                        }
                    }
                    if let Some(id) = best_id {
                        seeds.push(id);
                    } else {
                        break;
                    }
                }

                struct Axis {
                    cos_a: f32,
                    sin_a: f32,
                    share: f32,
                }
                let mut axes = Vec::with_capacity(seeds.len());
                let mut frontiers = Vec::with_capacity(seeds.len());
                let mut assigned = 0usize;

                for (c, &s_id) in seeds.iter().enumerate() {
                    self.terranes[s_id].continent_group = c as i32;
                    self.terranes[s_id].crust_thickness = 37.0 + rng.next_f32() * 5.5;
                    assigned += 1;
                    let ang = rng.next_f32() * std::f32::consts::PI;
                    axes.push(Axis {
                        cos_a: ang.cos(),
                        sin_a: ang.sin(),
                        share: 0.55 + rng.next_f32() * 0.90,
                    });
                    frontiers.push(vec![s_id]);
                }

                let sum_s: f32 = axes.iter().map(|a| a.share).sum();
                let quotas: Vec<usize> = axes
                    .iter()
                    .map(|a| ((a.share / sum_s) * total_target as f32).round().max(2.0) as usize)
                    .collect();
                let mut counts = vec![1usize; seeds.len()];

                let mut safety = 0;
                while assigned < total_target && safety < 800 {
                    safety += 1;
                    let mut progressed = false;

                    for c in 0..seeds.len() {
                        if counts[c] >= quotas[c] {
                            continue;
                        }
                        let sx = self.terranes[seeds[c]].x;
                        let sy = self.terranes[seeds[c]].y;
                        let ax = &axes[c];
                        let mut best_pick: Option<(usize, f32)> = None;

                        for &owned_id in &frontiers[c] {
                            let nbs = self.terranes[owned_id].neighbors.clone();
                            for n_id in nbs {
                                let nt = &self.terranes[n_id];
                                if nt.continent_group != -1 || nt.is_border {
                                    continue;
                                }
                                let touches_other = nt.neighbors.iter().any(|&nn| {
                                    let g = self.terranes[nn].continent_group;
                                    g != -1 && g != c as i32
                                });
                                if touches_other {
                                    continue;
                                }

                                let dx = nt.x - sx;
                                let dy = nt.y - sy;
                                let along = (dx * ax.cos_a + dy * ax.sin_a).abs();
                                let across = (-dx * ax.sin_a + dy * ax.cos_a).abs();
                                let aniso = 1.0 / (0.18 + across * 1.60 + along * 0.52);

                                let same_nb = nt
                                    .neighbors
                                    .iter()
                                    .filter(|&&nn| self.terranes[nn].continent_group == c as i32)
                                    .count();
                                let bay_factor = if same_nb <= 2 {
                                    1.30
                                } else if same_nb >= 5 {
                                    0.60
                                } else {
                                    1.0
                                };
                                let weight = aniso * bay_factor * (0.35 + rng.next_f32() * 1.35);

                                if best_pick.map_or(true, |(_, bw)| weight > bw) {
                                    best_pick = Some((n_id, weight));
                                }
                            }
                        }

                        if let Some((pick_id, _)) = best_pick {
                            let pl = &self.plates[self.terranes[pick_id].plate_id];
                            let tilt = (self.terranes[pick_id].x - pl.x) * pl.tilt_x
                                + (self.terranes[pick_id].y - pl.y) * pl.tilt_y;
                            self.terranes[pick_id].continent_group = c as i32;
                            self.terranes[pick_id].crust_thickness = (32.0 + tilt * 2.5 + rng.next_f32() * 6.5).clamp(27.5, 42.0);
                            frontiers[c].push(pick_id);
                            counts[c] += 1;
                            assigned += 1;
                            progressed = true;
                        }
                    }
                    if !progressed {
                        break;
                    }
                }
            }
        }

        // 4. Advect Terranes with their Tectonic Plate over Geological Time
        for t in &mut self.terranes {
            let pl = &mut self.plates[t.plate_id];
            if t.continent_group != -1 {
                pl.is_continental = true;
                pl.density = 2.70;
            }
            let shift = (age_norm - 0.25) * 0.055;
            t.x = (t.x0 + pl.vx * shift).clamp(0.05, aspect - 0.05);
            t.y = (t.y0 + pl.vy * shift).clamp(0.05, 0.95);
        }
    }

    pub fn generate(&mut self, params: &WorldParams, wonders: &[PlacedWonder]) -> WorldDataSheet {
        let t0 = Instant::now();
        self.resize(params.width.max(320), params.height.max(160));

        let sea = params.sea_level.clamp(0.15, 0.82);
        self.sea_level = sea;

        let mut rng = SeededRng::from_str(&format!("{}_pg_rust", params.seed));
        let noise_macro = Simplex2D::new(&format!("{}_macro", params.seed));
        let noise_coast = Simplex2D::new(&format!("{}_coast", params.seed));
        let noise_fold = Simplex2D::new(&format!("{}_fold", params.seed));
        let noise_fault = Simplex2D::new(&format!("{}_fault", params.seed));
        let noise_crater = Simplex2D::new(&format!("{}_crater", params.seed));
        let noise_temp = Simplex2D::new(&format!("{}_temp", params.seed));
        let noise_moist = Simplex2D::new(&format!("{}_moist", params.seed));
        let noise_ice = Simplex2D::new(&format!("{}_ice", params.seed));
        let noise_wonder = Simplex2D::new(&format!("{}_wonder", params.seed));

        let w = self.width;
        let h = self.height;
        let aspect = w as f32 / h as f32;
        let age_norm = (params.world_age_myr / 500.0).clamp(0.0, 1.0);

        // 1. Build Lithosphere Plates & Terranes
        self.build_lithosphere(params, age_norm, &mut rng);

        let octaves = params.octaves.clamp(2, 10);
        let freq = params.frequency.clamp(0.4, 5.0);
        let warp_amp = params.warp * 0.085;
        let ridged_mix = params.ridged.clamp(0.0, 1.0);
        let mtn_scale = params.mountain_height.clamp(0.0, 1.5) * 1.15;
        let tect_scale = params.tectonics.clamp(0.0, 1.0);
        let calanques_amp = params.calanques.clamp(0.0, 1.0);
        let canyon_amp = if params.carve_faults { params.canyons.clamp(0.0, 1.0) } else { 0.0 };
        let crater_amp = params.craters.clamp(0.0, 1.0);
        let volcano_amp = params.volcanoes.clamp(0.0, 1.0);
        let cont_count = params.continent_count;

        let terranes_ref = &self.terranes;
        let plates_ref = &self.plates;
        let sculpt_ref = &self.user_sculpt;

        // 2. Parallel Multi-Core Crustal Elevation, Subduction, Fold Belts, Fault Canyons & Calanques!
        let rows: Vec<Vec<(f32, u8, f32, f32)>> = (0..h)
            .into_par_iter()
            .map(|y| {
                let ny = y as f32 / h as f32;
                let cy = (ny - 0.5) * 2.0;
                let abs_lat = cy.abs();
                let mut row = Vec::with_capacity(w);

                for x in 0..w {
                    let idx = y * w + x;
                    let nx = (x as f32 / w as f32) * aspect;
                    let cx = (x as f32 / w as f32 - 0.5) * 2.0;

                    // Multi-scale domain torsion (`planetgen` warp!)
                    let w1x = noise_coast.fbm(nx * freq * 1.35, ny * freq * 1.35, 4, 0.54, 2.0) * warp_amp;
                    let w1y = noise_coast.fbm(nx * freq * 1.35 + 5.2, ny * freq * 1.35 + 1.7, 4, 0.54, 2.0) * warp_amp;
                    let w2x = noise_coast.fbm(nx * freq * 4.5, ny * freq * 4.5, 3, 0.52, 2.0) * (warp_amp * 0.28);
                    let w2y = noise_coast.fbm(nx * freq * 4.5 + 3.1, ny * freq * 4.5 + 7.4, 3, 0.52, 2.0) * (warp_amp * 0.28);
                    let wx = nx + w1x + w2x;
                    let wy = ny + w1y + w2y;

                    if cont_count == 0 {
                        let f = noise_macro.fbm(nx * freq * 1.6, ny * freq * 1.6, octaves, 0.5, 2.0);
                        let r = noise_fold.ridged(nx * freq * 2.8, ny * freq * 2.8, 4, 0.52, 2.1);
                        let mut e = sea - 0.14 + f * 0.05;
                        e = Self::apply_sculpt_val(sculpt_ref[idx], e, f, r, mtn_scale);
                        row.push((e.clamp(0.01, 1.0), 0, 0.0, 0.0));
                        continue;
                    }

                    // Exact unbucketed Power-Diagram Voronoi search across all ~160 terranes
                    let mut t1_idx = 0usize;
                    let mut t2_idx = 0usize;
                    let mut d1_pw = f32::INFINITY;
                    let mut d2_pw = f32::INFINITY;

                    for (ti, t) in terranes_ref.iter().enumerate() {
                        let dx = wx - t.x;
                        let dy = wy - t.y;
                        let pw = dx * dx + dy * dy - t.weight;
                        if pw < d1_pw {
                            d2_pw = d1_pw;
                            t2_idx = t1_idx;
                            d1_pw = pw;
                            t1_idx = ti;
                        } else if pw < d2_pw {
                            d2_pw = pw;
                            t2_idx = ti;
                        }
                    }

                    let d1 = d1_pw.max(0.0).sqrt();
                    let d2 = d2_pw.max(0.0).sqrt();
                    let t1 = &terranes_ref[t1_idx];
                    let t2 = &terranes_ref[t2_idx];
                    let p1_id = t1.plate_id;

                    let mut diff_plate_idx: Option<usize> = None;
                    let mut d_diff_plate_sq = f32::INFINITY;
                    let mut diff_cont_dist_sq = f32::INFINITY;

                    for (ti, t) in terranes_ref.iter().enumerate() {
                        let dx = wx - t.x;
                        let dy = wy - t.y;
                        let d_sq = dx * dx + dy * dy;
                        if t.plate_id != p1_id && d_sq < d_diff_plate_sq {
                            d_diff_plate_sq = d_sq;
                            diff_plate_idx = Some(ti);
                        }
                        if cont_count < 99
                            && t1.continent_group != -1
                            && t.continent_group != -1
                            && t.continent_group != t1.continent_group
                            && d_sq < diff_cont_dist_sq
                        {
                            diff_cont_dist_sq = d_sq;
                        }
                    }

                    // A) Airy Isostasy Crustal Thickness
                    let border_dist = (d2 - d1).max(0.0);
                    let margin_blend = 0.5 + 0.5 * (border_dist * 34.0).tanh();
                    let mut crust_km = t1.crust_thickness * margin_blend + t2.crust_thickness * (1.0 - margin_blend);

                    let fine_coast = noise_coast.fbm(nx * freq * 3.6 + w1x * 2.0, ny * freq * 3.6 + w1y * 2.0, octaves, 0.53, 2.05);
                    let macro_basin = noise_macro.fbm(nx * freq * 1.15, ny * freq * 1.15, 4, 0.5, 2.0);
                    let plain_meander = noise_coast.fbm(nx * 14.0, ny * 14.0, 3, 0.5, 2.0) * 0.008;

                    if crust_km > 14.5 && crust_km < 31.5 {
                        crust_km += fine_coast * (3.6 + calanques_amp * 2.8);
                    }

                    let mut e = if crust_km < 21.5 {
                        let ocean_norm = ((crust_km - 6.5) / 15.0).clamp(0.0, 1.0);
                        let shelf_curve = if ocean_norm < 0.76 {
                            ocean_norm * 0.62
                        } else {
                            0.4712 + ((ocean_norm - 0.76) / 0.24) * 0.5288
                        };
                        sea - 0.26 + shelf_curve * 0.26 + fine_coast * 0.015
                    } else {
                        let land_crust = ((crust_km - 21.5) / 20.5).max(0.0);
                        let plain_undulation = macro_basin * 0.026 + fine_coast * 0.013 + plain_meander;
                        sea + 0.009 + land_crust.powf(1.15) * 0.062 + plain_undulation.max(-0.007)
                    };

                    // Calanques / Glacial Fjords drowned coastal valleys (`calanques.wgsl`!)
                    if calanques_amp > 0.02 && (e - sea).abs() < 0.055 {
                        let fjord_lat_boost = if abs_lat > 0.52 { 1.35 } else { 0.85 };
                        let ria = noise_fold.ridged(wx * freq * 11.0, wy * freq * 11.0, 3, 0.55, 2.15);
                        if ria > 0.64 {
                            let cut = ((ria - 0.64) / 0.36).powf(1.4) * calanques_amp * 0.058 * fjord_lat_boost;
                            let coast_prox = 1.0 - ((e - sea).abs() / 0.055);
                            e -= cut * coast_prox;
                        }
                    }

                    // Glacial Lake Moraine Basins in high/temperate shields (`lake_abundance`!)
                    if params.lake_abundance > 0.05 && e > sea + 0.008 && e < sea + 0.11 {
                        let shield_lat = if abs_lat > 0.36 { 1.0 } else { 0.35 };
                        let kettle = noise_fault.noise(wx * 22.0, wy * 22.0);
                        if kettle < -0.46 {
                            let depth = ((-kettle - 0.46) / 0.54) * params.lake_abundance * 0.018 * shield_lat;
                            e -= depth;
                        }
                    }

                    let mut strait_mask = 1.0f32;
                    if diff_cont_dist_sq < f32::INFINITY {
                        let sep = diff_cont_dist_sq.sqrt() - d1;
                        if sep < 0.095 {
                            let trench = (1.0 - (sep.max(0.0) / 0.095)).powf(1.5);
                            e -= trench * 0.23;
                            strait_mask = 0.0;
                        }
                    }

                    // B) Tectonic Plate Collisions, Subductions, Volcanic Cones & Rifts
                    let mut stress_out = 0.0f32;
                    let mut wear_out = 0.0f32;

                    if let Some(other_ti) = diff_plate_idx {
                        if tect_scale > 0.01 {
                            let t_other = &terranes_ref[other_ti];
                            let p1 = &plates_ref[p1_id];
                            let p2 = &plates_ref[t_other.plate_id];

                            let dist_to_fault = ((d_diff_plate_sq.sqrt() - d1) * 0.55).max(0.0);

                            let mut nxf = p2.x - p1.x;
                            let mut nyf = p2.y - p1.y;
                            let n_len = nxf.hypot(nyf).max(1e-5);
                            nxf /= n_len;
                            nyf /= n_len;

                            let txf = -nyf;
                            let tyf = nxf;
                            let along_f = wx * txf + wy * tyf;
                            let across_f = wx * nxf + wy * nyf;

                            let parallel_folds = noise_fold.ridged(along_f * 3.8, across_f * 15.5, 4, 0.55, 2.1);
                            let alpine_peaks = noise_fold.ridged(wx * 9.5, wy * 9.5, 4, 0.54, 2.15);
                            let folded = (parallel_folds * 0.58 + alpine_peaks * 0.42) * (0.4 + 0.6 * ridged_mix);

                            let convergence = (p1.vx - p2.vx) * nxf + (p1.vy - p2.vy) * nyf;
                            let shear = ((p1.vx - p2.vx) * txf + (p1.vy - p2.vy) * tyf).abs();
                            stress_out = convergence * (-dist_to_fault * 22.0).exp();

                            let p1_cont = t1.continent_group != -1;
                            let p2_cont = t_other.continent_group != -1;

                            if convergence > 0.05 {
                                let v_mag = convergence.min(1.45) * tect_scale;
                                if p1_cont && p2_cont && strait_mask > 0.5 {
                                    // Continental-Continental Suture + Tibetan Back-Plateau
                                    let suture = Self::cortial_subduction_profile(dist_to_fault + 0.02, 0.032, 0.20);
                                    let plateau = if dist_to_fault < 0.16 {
                                        (1.0 - dist_to_fault / 0.16).powf(1.8) * 0.16
                                    } else {
                                        0.0
                                    };
                                    e += (suture * (0.32 + 0.78 * folded) + plateau) * v_mag * mtn_scale * 0.50;
                                } else if p1_cont && !p2_cont {
                                    // Andean Volcanic Cordillera + discrete Stratovolcano Peaks!
                                    let cordillera = Self::cortial_subduction_profile(dist_to_fault + 0.012, 0.038, 0.17);
                                    let mut uplift = cordillera * (0.26 + 0.84 * folded) * v_mag * mtn_scale * 0.48;
                                    if volcano_amp > 0.05 && dist_to_fault > 0.018 && dist_to_fault < 0.048 {
                                        let cone = (along_f * 52.0).sin().max(0.0).powf(6.0);
                                        uplift += cone * volcano_amp * 0.14 * v_mag;
                                    }
                                    e += uplift;
                                } else if !p1_cont && p2_cont {
                                    // Subduction Trench
                                    if dist_to_fault < 0.065 {
                                        e -= (1.0 - dist_to_fault / 0.065).powf(1.7) * v_mag * 0.20;
                                    }
                                } else if !p1_cont && !p2_cont && strait_mask > 0.5 {
                                    // Oceanic Volcanic Island Arc
                                    if p1.density < p2.density {
                                        let arc_prof = Self::cortial_subduction_profile(dist_to_fault, 0.024, 0.065);
                                        let beads = (along_f * 38.0 + fine_coast * 4.0).sin().max(0.0);
                                        e += arc_prof * beads.powf(1.5) * folded * v_mag * (0.26 + volcano_amp * 0.20 + mtn_scale * 0.18);
                                    } else if dist_to_fault < 0.045 {
                                        e -= (1.0 - dist_to_fault / 0.045).powf(1.8) * v_mag * 0.16;
                                    }
                                }
                            } else if convergence < -0.06 {
                                // Divergent Rift Graben & Horst Shoulders (`faults.wgsl`)
                                let div_mag = (-convergence).min(1.35) * tect_scale * (0.55 + age_norm * 0.75);
                                if p1_cont {
                                    if dist_to_fault < 0.085 {
                                        let graben = if dist_to_fault < 0.030 {
                                            (1.0 - dist_to_fault / 0.030).powf(1.4)
                                        } else {
                                            0.0
                                        };
                                        let horst = Self::cortial_subduction_profile(dist_to_fault, 0.044, 0.085);
                                        e -= graben * div_mag * (0.10 + age_norm * 0.13);
                                        e += horst * div_mag * 0.09 * folded;
                                    }
                                } else if dist_to_fault < 0.07 {
                                    e += (1.0 - dist_to_fault / 0.07).powf(1.6) * div_mag * 0.09 * parallel_folds;
                                }
                            } else if params.carve_faults && shear > 0.25 && dist_to_fault < 0.018 && p1_cont {
                                // Transform Fault Valley (San Andreas / Dead Sea linear strike-slip valley!)
                                let groove = (1.0 - dist_to_fault / 0.018).powf(2.0);
                                e -= groove * shear.min(1.2) * 0.045 * tect_scale;
                            }
                        }
                    }

                    // C) Ancient Eroded Intra-Cratonic Massifs
                    if e > sea + 0.01 && strait_mask > 0.5 {
                        let ancient_axis = noise_macro.noise(wx * 1.8 + 7.7, wy * 1.8 - 4.1);
                        if ancient_axis > 0.32 {
                            let belt = (ancient_axis - 0.32) / 0.68;
                            let fold = noise_fold.ridged(wx * 8.0 + wy * 3.0, wy * 8.0 - wx * 3.0, 3, 0.5, 2.0);
                            let age_decay = (1.0 - age_norm * 0.68).max(0.22);
                            e += belt * fold * mtn_scale * 0.22 * age_decay;
                            wear_out = belt * (0.35 + age_norm * 0.65);
                        }
                    }

                    // D) Carved Terraced Canyons & Fault Scarps (`faults.wgsl`!)
                    if canyon_amp > 0.02 && e > sea + 0.045 {
                        let canyon_line = 1.0 - noise_fault.fbm(wx * 4.2 + 2.1, wy * 4.2 - 1.4, 4, 0.56, 2.1).abs();
                        if canyon_line > 0.86 {
                            let t_c = (canyon_line - 0.86) / 0.14;
                            // Stepped sandstone/mesa canyon walls!
                            let terrace = (t_c * 5.0).floor() / 5.0 * 0.5 + t_c * 0.5;
                            let plateau_excess = (e - (sea + 0.02)).max(0.0);
                            e -= (terrace * canyon_amp * 0.14).min(plateau_excess * 0.82);
                        }
                    }

                    // E) Optional Ancient Impact Craters (`craters`)
                    if crater_amp > 0.02 {
                        let c_cell = noise_crater.ridged(nx * 5.5, ny * 5.5, 2, 0.5, 2.2);
                        if c_cell > 0.78 {
                            let r_c = (c_cell - 0.78) / 0.22;
                            let bowl = if r_c > 0.35 {
                                -((r_c - 0.35) / 0.65).powf(1.3) * 0.11
                            } else {
                                (r_c / 0.35 * std::f32::consts::PI).sin() * 0.045
                            };
                            e += bowl * crater_amp;
                        }
                    }

                    // F) Manual User Sculpting
                    e = Self::apply_sculpt_val(
                        sculpt_ref[idx],
                        e,
                        fine_coast,
                        noise_fold.ridged(wx * 7.0, wy * 7.0, 4, 0.54, 2.1),
                        mtn_scale,
                    );

                    // Outer ocean margin (only when continent_count in 1..=7 so worlds frame cleanly)
                    if cont_count >= 1 && cont_count <= 7 {
                        let edge = cx.abs().max(cy.abs());
                        if edge > 0.86 {
                            let f = (edge - 0.86) / 0.14;
                            e -= f * f * 0.26;
                        }
                    }

                    row.push((e.clamp(0.01, 1.0), p1_id as u8, stress_out, wear_out));
                }
                row
            })
            .collect();

        let mut plate_pixel_counts = vec![0usize; self.plates.len().max(1)];
        for (y, row) in rows.into_iter().enumerate() {
            let base = y * w;
            for (x, (e, pid, stress, wear)) in row.into_iter().enumerate() {
                let idx = base + x;
                self.elevation[idx] = e;
                self.plate_id[idx] = pid;
                self.tectonic_stress[idx] = stress;
                self.erosion_wear[idx] = wear;
                if (pid as usize) < plate_pixel_counts.len() {
                    plate_pixel_counts[pid as usize] += 1;
                }
            }
        }
        let total_px = (w * h) as f32;
        for pl in &mut self.plates {
            pl.area_pct = (plate_pixel_counts[pl.id] as f32 / total_px) * 100.0;
        }

        // 3. Wonders & Floating Sky Islands
        self.wonder_mask.fill(0);
        self.wonder_power.fill(0.0);
        self.sky_island_mask.fill(0);
        self.sky_island_elev.fill(0.0);
        self.sky_shadow.fill(0.0);
        if !wonders.is_empty() {
            self.apply_wonders(wonders, &noise_wonder, &noise_fold);
        }

        // 4. Physical Temperature (°C) & 2D Atmospheric Wind + Moisture Advection
        let eq_t = params.equator_temp_c;
        let po_t = params.pole_temp_c;
        let lapse = params.lapse_rate;

        for y in 0..h {
            let ny = y as f32 / h as f32;
            let cy = (ny - 0.5) * 2.0;
            let lat_curve = 1.0 - cy.abs().powf(1.62);
            for x in 0..w {
                let idx = y * w + x;
                let nx = (x as f32 / w as f32) * aspect;
                let e = self.elevation[idx];
                let alt_km = if e > sea {
                    ((e - sea) / (1.0 - sea).max(0.01)).powf(1.22) * 8.848
                } else {
                    0.0
                };
                let local_c = noise_temp.fbm(nx * 2.4, ny * 2.4, 3, 0.5, 2.0) * 4.5;
                let temp_c = po_t + (eq_t - po_t) * lat_curve + local_c - alt_km * lapse;
                self.temp_celsius[idx] = temp_c;
                self.temperature[idx] = ((temp_c + 32.0) / 66.0).clamp(0.0, 1.0);

                let base_m = noise_moist.fbm(nx * 2.6, ny * 2.6, 4, 0.52, 2.0) * 0.5 + 0.5;
                let moist_bias = (params.moisture_level - 0.5) * 0.65;
                self.moisture[idx] = (base_m * 0.65 + 0.12 + moist_bias).clamp(0.04, 1.0);
            }
        }

        self.simulate_2d_winds_and_rain_shadow(params.rain_shadow.clamp(0.0, 1.0), params.seasonality);

        // 5. Coupled FastScape Implicit Stream-Power-Law Erosion (`simulated_hd`) + Organic Lakes & Rivers!
        self.sediment.fill(0.0);
        let sim_cycles = if params.simulated_hd { 4 } else { 1 };
        let sim_str = if params.simulated_hd { params.simulation_strength } else { 0.05 };
        self.simulate_fastscape_and_hydrology(age_norm, sim_cycles, sim_str, params.river_density, params.lake_abundance);

        // 6. Compute Local Surface Slope, Coral Reefs (`reefs_atolls`) & Fractured Polar Sea-Ice Pack (`carte.png`!)
        self.compute_slope_ice_and_reefs(params, &noise_ice);

        // 7. Apply Regional Fantasy Climate Overrides
        for i in 0..(w * h) {
            let reg = self.fantasy_region_mask[i];
            let s = self.fantasy_region_strength[i];
            if reg == 6 && s > 0.15 {
                self.temp_celsius[i] -= s * 38.0;
                self.temperature[i] = ((self.temp_celsius[i] + 32.0) / 66.0).clamp(0.0, 1.0);
            } else if reg == 2 && s > 0.15 {
                self.moisture[i] = (self.moisture[i] + s * 0.60).min(1.0);
            } else if reg == 1 && s > 0.15 {
                self.moisture[i] = (self.moisture[i] - s * 0.55).max(0.0);
            }
        }

        // 8. Classify Biomes & Build `planetgen`-Style Physical Data Sheet (`Fiche du Monde`)
        let mut land_px = 0usize;
        let mut lake_px = 0usize;
        let mut ice_px = 0usize;
        let mut peak_max = sea;
        let mut trench_min = sea;
        let mut temp_sum = 0.0f64;

        for i in 0..(w * h) {
            let e = self.elevation[i];
            temp_sum += self.temp_celsius[i] as f64;
            if self.ice_cover[i] > 0.45 {
                ice_px += 1;
            }
            if self.is_ocean[i] == 0 {
                land_px += 1;
                if self.is_lake[i] != 0 {
                    lake_px += 1;
                }
                if e > peak_max {
                    peak_max = e;
                }
            } else if e < trench_min {
                trench_min = e;
            }
            self.biomes[i] = self.classify_biome(i, params);
        }

        let continent_count = self.count_major_landmasses();
        let land_pct = (land_px as f32 / total_px) * 100.0;
        let ocean_pct = 100.0 - land_pct;
        let ice_pct = (ice_px as f32 / total_px) * 100.0;
        let lake_pct = (lake_px as f32 / total_px) * 100.0;

        let highest_peak_m = if peak_max > sea {
            (((peak_max - sea) / (1.0 - sea).max(0.01)).powf(1.22) * 8848.0).round() as i32
        } else {
            0
        };
        let deepest_trench_m = if trench_min < sea {
            (((sea - trench_min) / sea.max(0.01)).powf(1.15) * 9200.0).round() as i32
        } else {
            0
        };

        let r_km = params.radius_km.max(500.0);
        let circ_km = std::f32::consts::TAU * r_km;
        let surf_mkm2 = (4.0 * std::f32::consts::PI * r_km * r_km) / 1_000_000.0;
        let gravity_g = (r_km / 6371.0) * (params.density_gcm3 / 5.51);
        let escape_kms = 11.186 * (gravity_g * (r_km / 6371.0)).max(0.01).sqrt();
        let km_per_pixel = circ_km / (w as f32);
        let temp_mean_c = (temp_sum / (w * h) as f64) as f32;

        let cont_plates = self.plates.iter().filter(|p| p.is_continental).count();
        let prefix = params.archetype.chars().take(3).collect::<String>().to_uppercase();
        let world_code = format!("{}-{}", prefix, params.seed);

        let liquid_word = if params.molten_seas { "Les océans de magma couvrent" } else { "Les océans et mers couvrent" };
        let summary_text = format!(
            "Sa lithosphère âgée de {:.0} Ma est découpée en {} plaques tectoniques (dont {} portent des cratons continentaux), formant {} continent{} majeur{}. {} {:.1} % de la surface et les glaces {:.1} %. Le relief culmine à {} m.",
            params.world_age_myr,
            self.plates.len(),
            cont_plates,
            continent_count,
            if continent_count > 1 { "s" } else { "" },
            if continent_count > 1 { "s" } else { "" },
            liquid_word,
            ocean_pct,
            ice_pct,
            highest_peak_m
        );

        let habitability_verdict = if params.molten_seas {
            "Inhabitable (océans de lave en fusion et volcanisme extrême).".to_string()
        } else if temp_mean_c > 45.0 {
            "Marginale : fournaise aride, l'eau douce ne subsiste qu'en altitude.".to_string()
        } else if temp_mean_c < -22.0 {
            "Glaciaire : monde figé sous l'inlandsis, seules les côtes équatoriales dégèlent.".to_string()
        } else if ocean_pct < 8.0 {
            "Aride continentale : mers rares, grands bassins endoréiques et steppes.".to_string()
        } else {
            "Optimale (monde tempéré vivant à cycle hydrologique complet).".to_string()
        };

        let plate_summaries = self
            .plates
            .iter()
            .map(|p| PlateSummary {
                id: p.id,
                x: p.x / aspect,
                y: p.y,
                vx: p.vx,
                vy: p.vy,
                is_continental: p.is_continental,
                area_pct: p.area_pct,
            })
            .collect();

        WorldDataSheet {
            elapsed_ms: t0.elapsed().as_millis(),
            width: w,
            height: h,
            world_code,
            summary_text,
            habitability_verdict,
            radius_km: r_km,
            circumference_km: circ_km,
            surface_million_km2: surf_mkm2,
            gravity_g,
            escape_kms,
            km_per_pixel,
            ocean_pct,
            land_pct,
            ice_pct,
            lake_pct,
            continent_count,
            plate_count: self.plates.len(),
            continental_plates: cont_plates,
            highest_peak_m,
            deepest_trench_m,
            temp_equator_c: eq_t,
            temp_poles_c: po_t,
            temp_mean_c,
            plates: plate_summaries,
        }
    }

    #[inline]
    fn apply_sculpt_val(sculpt: f32, e: f32, fractal: f32, ridge: f32, mtn_amp: f32) -> f32 {
        if sculpt.abs() <= 0.001 {
            return e;
        }
        let coastal_f = fractal * 0.075;
        if sculpt > 0.0 {
            let mtn_boost = if sculpt > 0.30 {
                ridge.powf(1.35) * (sculpt - 0.30) * (0.50 + mtn_amp * 0.70)
            } else {
                0.0
            };
            e + sculpt * 0.65 + coastal_f * (sculpt * 3.0).min(1.0) + mtn_boost
        } else {
            e + sculpt * 0.65 + coastal_f * (-sculpt * 3.0).min(1.0)
        }
    }

    fn simulate_2d_winds_and_rain_shadow(&mut self, strength: f32, seasonality: f32) {
        let w = self.width;
        let h = self.height;
        let sea = self.sea_level;

        let mut moist_west = vec![0.5f32; w * h];
        let mut moist_east = vec![0.5f32; w * h];

        let mut vapor = vec![0.78f32; h];
        let mut vapor_next = vec![0.78f32; h];
        let mut prev_alt = vec![0.0f32; h];

        for x in 0..w {
            vapor_next[0] = vapor[0] * 0.85 + vapor[1.min(h - 1)] * 0.15;
            vapor_next[h - 1] = vapor[h - 1] * 0.85 + vapor[h.saturating_sub(2)] * 0.15;
            for y in 1..(h - 1) {
                vapor_next[y] = vapor[y] * 0.72 + (vapor[y - 1] + vapor[y + 1]) * 0.14;
            }
            std::mem::swap(&mut vapor, &mut vapor_next);

            for y in 0..h {
                let idx = y * w + x;
                let e = self.elevation[idx];
                if e < sea {
                    vapor[y] = (vapor[y] + 0.015 + self.temperature[idx] * 0.022).min(1.0);
                    prev_alt[y] = 0.0;
                    moist_west[idx] = 1.0;
                } else {
                    let alt = (e - sea) / (1.0 - sea).max(0.01);
                    let climb = (alt - prev_alt[y]).max(0.0);
                    let orog = climb * 3.9 * vapor[y];
                    moist_west[idx] = (vapor[y] * 0.86 + orog * 2.2).min(1.0);
                    vapor[y] = (vapor[y] - vapor[y] * 0.0015 - orog * 0.68 - (alt - 0.28).max(0.0) * 0.016).max(0.04);
                    prev_alt[y] = alt;
                }
            }
        }

        vapor.fill(0.78);
        prev_alt.fill(0.0);

        for x in (0..w).rev() {
            vapor_next[0] = vapor[0] * 0.85 + vapor[1.min(h - 1)] * 0.15;
            vapor_next[h - 1] = vapor[h - 1] * 0.85 + vapor[h.saturating_sub(2)] * 0.15;
            for y in 1..(h - 1) {
                vapor_next[y] = vapor[y] * 0.72 + (vapor[y - 1] + vapor[y + 1]) * 0.14;
            }
            std::mem::swap(&mut vapor, &mut vapor_next);

            for y in 0..h {
                let idx = y * w + x;
                let e = self.elevation[idx];
                if e < sea {
                    vapor[y] = (vapor[y] + 0.015 + self.temperature[idx] * 0.022).min(1.0);
                    prev_alt[y] = 0.0;
                    moist_east[idx] = 1.0;
                } else {
                    let alt = (e - sea) / (1.0 - sea).max(0.01);
                    let climb = (alt - prev_alt[y]).max(0.0);
                    let orog = climb * 3.9 * vapor[y];
                    moist_east[idx] = (vapor[y] * 0.86 + orog * 2.2).min(1.0);
                    vapor[y] = (vapor[y] - vapor[y] * 0.0015 - orog * 0.68 - (alt - 0.28).max(0.0) * 0.016).max(0.04);
                    prev_alt[y] = alt;
                }
            }
        }

        for y in 0..h {
            let signed_lat = (y as f32 / h as f32 - 0.5) * 2.0; // -1 North, +1 South
            let raw_lat = signed_lat.abs();
            for x in 0..w {
                let idx = y * w + x;
                let rossby = ((x as f32 / w as f32) * std::f32::consts::TAU * 2.0).sin() * 0.042;
                let lat = (raw_lat + rossby).clamp(0.0, 1.0);

                let westerly_w = if lat > 0.20 && lat < 0.88 {
                    if lat < 0.46 {
                        let t = (lat - 0.20) / 0.26;
                        t * t * (3.0 - 2.0 * t)
                    } else if lat <= 0.66 {
                        1.0
                    } else {
                        let t = 1.0 - (lat - 0.66) / 0.22;
                        t * t * (3.0 - 2.0 * t)
                    }
                } else {
                    0.0
                };

                // Store simulated 2D surface wind vector (Trade winds, Westerlies, Coriolis deflection)
                self.wind_u[idx] = westerly_w * 2.0 - 1.0; // +1 Eastward, -1 Westward
                self.wind_v[idx] = -signed_lat.signum() * (1.0 - westerly_w) * 0.35 + rossby * 2.2;

                if self.elevation[idx] < sea {
                    continue;
                }

                let hadley_dist = ((lat - 0.34) / 0.16).abs();
                let hadley_dry = if hadley_dist < 1.0 {
                    (1.0 - hadley_dist * hadley_dist) * (0.12 + seasonality * 0.10)
                } else {
                    0.0
                };

                if strength > 0.01 {
                    let wind_m = (moist_west[idx] * westerly_w + moist_east[idx] * (1.0 - westerly_w) - hadley_dry).max(0.03);
                    self.moisture[idx] =
                        (self.moisture[idx] * (1.0 - strength * 0.65) + wind_m * (strength * 0.65)).clamp(0.0, 1.0);
                }
            }
        }

        let copy_m = self.moisture.clone();
        for y in 1..(h - 1) {
            for x in 1..(w - 1) {
                let idx = y * w + x;
                if self.elevation[idx] < sea {
                    continue;
                }
                let sum = copy_m[idx] * 4.0
                    + copy_m[idx - 1]
                    + copy_m[idx + 1]
                    + copy_m[idx - w]
                    + copy_m[idx + w]
                    + (copy_m[idx - w - 1] + copy_m[idx - w + 1] + copy_m[idx + w - 1] + copy_m[idx + w + 1]) * 0.5;
                self.moisture[idx] = sum / 10.0;
            }
        }
    }

    fn simulate_fastscape_and_hydrology(
        &mut self,
        age_norm: f32,
        num_cycles: usize,
        sim_strength: f32,
        river_density: f32,
        lake_abundance: f32,
    ) {
        let w = self.width;
        let h = self.height;
        let size = w * h;
        let sea = self.sea_level;

        self.is_ocean.fill(0);
        self.is_lake.fill(0);
        self.river_flow.fill(0.0);

        let mut queue = Vec::with_capacity(size / 2);
        for x in 0..w {
            if self.elevation[x] < sea {
                self.is_ocean[x] = 1;
                queue.push(x);
            }
            let bot = (h - 1) * w + x;
            if self.elevation[bot] < sea {
                self.is_ocean[bot] = 1;
                queue.push(bot);
            }
        }
        for y in 1..(h - 1) {
            let l = y * w;
            let r = y * w + (w - 1);
            if self.elevation[l] < sea {
                self.is_ocean[l] = 1;
                queue.push(l);
            }
            if self.elevation[r] < sea {
                self.is_ocean[r] = 1;
                queue.push(r);
            }
        }
        for i in 0..size {
            if self.is_ocean[i] == 0 && (self.wonder_mask[i] == 3 || self.user_sculpt[i] < -0.16) && self.elevation[i] < sea {
                self.is_ocean[i] = 1;
                queue.push(i);
            }
        }

        let mut q_head = 0;
        while q_head < queue.len() {
            let curr = queue[q_head];
            q_head += 1;
            let cx = curr % w;
            let cy = curr / w;
            if cx > 0 && self.is_ocean[curr - 1] == 0 && self.elevation[curr - 1] < sea {
                self.is_ocean[curr - 1] = 1;
                queue.push(curr - 1);
            }
            if cx + 1 < w && self.is_ocean[curr + 1] == 0 && self.elevation[curr + 1] < sea {
                self.is_ocean[curr + 1] = 1;
                queue.push(curr + 1);
            }
            if cy > 0 && self.is_ocean[curr - w] == 0 && self.elevation[curr - w] < sea {
                self.is_ocean[curr - w] = 1;
                queue.push(curr - w);
            }
            if cy + 1 < h && self.is_ocean[curr + w] == 0 && self.elevation[curr + w] < sea {
                self.is_ocean[curr + w] = 1;
                queue.push(curr + w);
            }
        }

        for i in 0..size {
            if self.is_ocean[i] == 0 && self.elevation[i] < sea {
                self.elevation[i] = sea + 0.002 + (self.elevation[i] / sea) * 0.007;
            }
        }

        let cycles = num_cycles.max(1);
        let erodibility_k = ((0.016 + age_norm * 0.042) * sim_strength) / (cycles as f32);

        let d_dx: [isize; 8] = [-1, 1, 0, 0, -1, 1, -1, 1];
        let d_dy: [isize; 8] = [0, 0, -1, 1, -1, -1, 1, 1];
        let d_dist: [f32; 8] = [1.0, 1.0, 1.0, 1.0, 1.4142, 1.4142, 1.4142, 1.4142];

        let mut visited = vec![0u8; size];
        let mut downstream = vec![usize::MAX; size];
        let mut step_len = vec![1.0f32; size];
        let mut drainage_order = Vec::with_capacity(size);
        let mut heap = BinaryHeap::with_capacity(size / 2);

        for cycle in 0..cycles {
            visited.fill(0);
            downstream.fill(usize::MAX);
            drainage_order.clear();
            heap.clear();

            for i in 0..size {
                if self.is_ocean[i] != 0 {
                    visited[i] = 1;
                    self.water_surface[i] = self.elevation[i];
                    heap.push(HeapNode {
                        prio: self.elevation[i],
                        idx: i,
                    });
                }
            }
            if heap.is_empty() {
                for x in 0..w {
                    visited[x] = 1;
                    self.water_surface[x] = self.elevation[x];
                    heap.push(HeapNode {
                        prio: self.elevation[x],
                        idx: x,
                    });
                }
            }

            let eps = 1e-5f32;
            while let Some(HeapNode { idx: curr, .. }) = heap.pop() {
                let cx = (curr % w) as isize;
                let cy = (curr / w) as isize;
                let surf = self.water_surface[curr];

                for d in 0..8 {
                    let nx = cx + d_dx[d];
                    let ny = cy + d_dy[d];
                    if nx < 0 || nx >= w as isize || ny < 0 || ny >= h as isize {
                        continue;
                    }
                    let n_idx = (ny as usize) * w + (nx as usize);
                    if visited[n_idx] != 0 {
                        continue;
                    }
                    visited[n_idx] = 1;
                    downstream[n_idx] = curr;
                    step_len[n_idx] = d_dist[d];
                    drainage_order.push(n_idx);

                    let ne = self.elevation[n_idx];
                    let ws = if ne <= surf { surf + eps } else { ne };
                    self.water_surface[n_idx] = ws;
                    heap.push(HeapNode { prio: ws, idx: n_idx });
                }
            }

            for i in 0..size {
                if self.is_ocean[i] == 0 {
                    let m = self.moisture[i];
                    let alt = ((self.elevation[i] - sea) / (1.0 - sea).max(0.01)).max(0.0);
                    self.drainage_area[i] = 0.25 + m * m * (0.85 + alt * 1.25);
                } else {
                    self.drainage_area[i] = 0.0;
                }
            }

            for &u in drainage_order.iter().rev() {
                let down = downstream[u];
                if down != usize::MAX {
                    self.drainage_area[down] += self.drainage_area[u] * (0.996 + self.moisture[u] * 0.004);
                }
            }

            if sim_strength > 0.02 {
                for &u in &drainage_order {
                    let down = downstream[u];
                    if down == usize::MAX {
                        continue;
                    }
                    let hu = self.elevation[u];
                    let h_down = self.elevation[down];
                    if hu <= h_down || hu <= sea + 0.0025 {
                        continue;
                    }

                    let k_local = erodibility_k * (1.0 + self.erosion_wear[u] * 0.45);
                    let area_term = self.drainage_area[u].powf(0.44);
                    let factor = (k_local * area_term) / step_len[u];

                    let h_new = (hu + factor * h_down.max(sea + 0.001)) / (1.0 + factor);
                    let incised = hu - h_new;
                    self.elevation[u] = h_new;

                    if incised > 0.0004 && self.is_ocean[down] == 0 {
                        let dep = incised * (0.30 + age_norm * 0.28);
                        self.sediment[down] += incised * 15.0;
                        if self.elevation[down] < sea + 0.085 {
                            self.elevation[down] = (self.elevation[down] + dep * 0.35).min(hu - 0.0002);
                        }
                    }
                }
            }

            if cycle + 1 < cycles && cycle < 2 {
                let copy = self.elevation.clone();
                let talus_limit = 0.025 - age_norm * 0.010;
                for y in 1..(h - 1) {
                    for x in 1..(w - 1) {
                        let idx = y * w + x;
                        let e = copy[idx];
                        if e < sea + 0.035 {
                            continue;
                        }
                        let avg = (copy[idx - 1] + copy[idx + 1] + copy[idx - w] + copy[idx + w]) * 0.25;
                        if e - avg > talus_limit {
                            self.elevation[idx] = e - (e - avg - talus_limit) * 0.40;
                        }
                    }
                }
            }

            if cycle + 1 == cycles {
                let scale_area = (size as f32) / (1080.0 * 540.0);
                let min_stream_area = (38.0 + (1.0 - river_density) * 260.0) * scale_area.sqrt();
                let lake_thresh = (0.0065 - lake_abundance * 0.0045).max(0.0015);

                for i in 0..size {
                    if self.is_ocean[i] != 0 {
                        continue;
                    }
                    let lake_depth = self.water_surface[i] - self.elevation[i];
                    let area = self.drainage_area[i];

                    if lake_abundance > 0.02
                        && lake_depth > lake_thresh
                        && area > min_stream_area * (0.55 - lake_abundance * 0.35)
                        && self.moisture[i] > 0.20
                    {
                        self.is_lake[i] = 1;
                        self.moisture[i] = (self.moisture[i] + 0.22).min(1.0);
                    } else if river_density > 0.01 && area >= min_stream_area {
                        let strength = (((area - min_stream_area) / (min_stream_area * 4.0)).powf(0.50) + 0.30).min(2.6);
                        self.river_flow[i] = strength;
                        self.moisture[i] = (self.moisture[i] + 0.16).min(1.0);
                    }
                }
            }
        }
    }

    fn compute_slope_ice_and_reefs(&mut self, params: &WorldParams, noise_ice: &Simplex2D) {
        let w = self.width;
        let h = self.height;
        let aspect = w as f32 / h as f32;
        let sea = self.sea_level;

        self.ice_cover.fill(0.0);
        self.reef_mask.fill(0.0);

        for y in 0..h {
            let ym1 = y.saturating_sub(1);
            let yp1 = (y + 1).min(h - 1);
            let ny = y as f32 / h as f32;

            for x in 0..w {
                let xm1 = x.saturating_sub(1);
                let xp1 = (x + 1).min(w - 1);
                let idx = y * w + x;
                let nx = (x as f32 / w as f32) * aspect;

                let dedx = (self.elevation[y * w + xp1] - self.elevation[y * w + xm1]) * 38.0;
                let dedy = (self.elevation[yp1 * w + x] - self.elevation[ym1 * w + x]) * 38.0;
                self.slope[idx] = (dedx * dedx + dedy * dedy).sqrt();

                let tc = self.temp_celsius[idx];
                let e = self.elevation[idx];

                // Fractured Polar Sea-Ice Floes & Drift Ice (`carte.png` look!)
                if params.ice_caps && !params.molten_seas {
                    if self.is_ocean[idx] != 0 {
                        if tc < -1.2 {
                            let floe_noise = noise_ice.ridged(nx * 18.0, ny * 18.0, 4, 0.58, 2.2);
                            let fine_pack = noise_ice.fbm(nx * 46.0, ny * 46.0, 3, 0.55, 2.0) * 0.5 + 0.5;
                            let freeze_deg = ((-1.2 - tc) / 13.5).clamp(0.0, 1.0);
                            if freeze_deg > 0.72 {
                                // Solid polar pack ice crossed by dark leads/cracks!
                                let lead = if floe_noise > 0.86 { 0.35 } else { 1.0 };
                                self.ice_cover[idx] = (freeze_deg * lead).clamp(0.0, 1.0);
                            } else {
                                // Marginal ice zone: granular drifting floes!
                                let pack = (freeze_deg * 1.35 + fine_pack * 0.55 - 0.55).clamp(0.0, 1.0);
                                self.ice_cover[idx] = pack * floe_noise;
                            }
                        }
                    } else if tc < -5.5 && self.moisture[idx] > 0.16 {
                        self.ice_cover[idx] = ((-5.5 - tc) / 12.0).clamp(0.0, 1.0);
                    }
                }

                // Coral Reefs & Turquoise Lagoons in warm shallow tropical waters!
                if params.reefs_atolls > 0.02 && !params.molten_seas && self.is_ocean[idx] != 0 && tc > 19.0 {
                    let depth = (sea - e) / sea.max(0.01);
                    if depth < 0.075 {
                        let coral = noise_ice.ridged(nx * 28.0 + 3.7, ny * 28.0 - 2.1, 3, 0.55, 2.1);
                        let warmth = ((tc - 19.0) / 10.0).clamp(0.0, 1.0);
                        let shallowness = 1.0 - depth / 0.075;
                        self.reef_mask[idx] = (coral * warmth * shallowness * params.reefs_atolls * 1.3).clamp(0.0, 1.0);
                    }
                }
            }
        }
    }

    fn apply_wonders(&mut self, wonders: &[PlacedWonder], noise_wonder: &Simplex2D, noise_ridge: &Simplex2D) {
        let w = self.width;
        let h = self.height;
        let aspect = w as f32 / h as f32;
        let sea = self.sea_level;

        for item in wonders {
            if !item.enabled {
                continue;
            }
            let ax = item.x * w as f32;
            let ay = item.y * h as f32;
            let rad_px = (item.radius * (w.min(h) as f32)).max(6.0);
            let power = (item.intensity / 100.0).clamp(0.1, 1.0);

            if item.kind == WonderKind::SkyIslands {
                let outer = rad_px * 1.5;
                let sh_dx = (14.0 + rad_px * 0.24).round() as isize;
                let sh_dy = (18.0 + rad_px * 0.30).round() as isize;

                let x0 = ((ax - outer).floor() as isize).max(0) as usize;
                let x1 = ((ax + outer).ceil() as usize).min(w - 1);
                let y0 = ((ay - outer).floor() as isize).max(0) as usize;
                let y1 = ((ay + outer).ceil() as usize).min(h - 1);

                for y in y0..=y1 {
                    let ny = y as f32 / h as f32;
                    for x in x0..=x1 {
                        let nx = (x as f32 / w as f32) * aspect;
                        let dist = (x as f32 - ax).hypot(y as f32 - ay) / rad_px;
                        if dist > 1.35 {
                            continue;
                        }
                        let cluster = noise_wonder.fbm(nx * 11.5 + ax * 0.01, ny * 11.5 + ay * 0.01, 4, 0.56, 2.0);
                        let shard = (1.0 - dist.powf(1.35)) * 0.72 + cluster * 0.52;

                        if shard > 0.24 {
                            let idx = y * w + x;
                            let top_h = ((shard - 0.24) * 1.8 * power).min(1.0);
                            self.sky_island_mask[idx] = 1;
                            self.sky_island_elev[idx] = 0.55 + top_h * 0.45;

                            let sx = x as isize + sh_dx;
                            let sy = y as isize + sh_dy;
                            if sx >= 0 && sx < w as isize && sy >= 0 && sy < h as isize {
                                let s_idx = (sy as usize) * w + (sx as usize);
                                self.sky_shadow[s_idx] = self.sky_shadow[s_idx].max((0.36 + top_h * 0.28).min(0.62));
                            }

                            let cliff_depth = (4.0 + top_h * 11.0).round() as usize;
                            for cy_off in 1..=cliff_depth {
                                let hy = y + cy_off;
                                if hy >= h {
                                    break;
                                }
                                let h_idx = hy * w + x;
                                if self.sky_island_mask[h_idx] != 1 {
                                    let taper = 1.0 - (cy_off as f32) / (cliff_depth as f32 + 1.0);
                                    let jag = noise_ridge.ridged(nx * 24.0, (hy as f32 / h as f32) * 24.0, 2, 0.5, 2.0);
                                    if taper + jag * 0.35 > 0.38 {
                                        self.sky_island_mask[h_idx] = 2;
                                        self.sky_island_elev[h_idx] = 0.30 + taper * 0.25;
                                    }
                                }
                            }

                            if top_h > 0.25 && top_h < 0.42 && cluster > 0.18 && ((x + y) % 7 == 0) {
                                let fall_len = (8.0 + rad_px * 0.22).round() as usize;
                                for fy in 2..=fall_len {
                                    let wy = y + fy;
                                    if wy >= h {
                                        break;
                                    }
                                    let w_idx = wy * w + x;
                                    if self.sky_island_mask[w_idx] == 0 {
                                        self.sky_island_mask[w_idx] = 3;
                                        self.sky_island_elev[w_idx] = 1.0 - (fy as f32 / fall_len as f32);
                                    }
                                }
                            }
                        }
                    }
                }
                continue;
            }

            let outer = rad_px * 1.45;
            let x0 = ((ax - outer).floor() as isize).max(0) as usize;
            let x1 = ((ax + outer).ceil() as usize).min(w - 1);
            let y0 = ((ay - outer).floor() as isize).max(0) as usize;
            let y1 = ((ay + outer).ceil() as usize).min(h - 1);

            for y in y0..=y1 {
                let ny = y as f32 / h as f32;
                for x in x0..=x1 {
                    let nx = (x as f32 / w as f32) * aspect;
                    let dx = x as f32 - ax;
                    let dy = y as f32 - ay;
                    let raw_dist = dx.hypot(dy);
                    if raw_dist > outer {
                        continue;
                    }
                    let angle = dy.atan2(dx);
                    let org = noise_wonder.fbm(nx * 6.4, ny * 6.4, 4, 0.58, 2.0);
                    let eff_dist = raw_dist / (rad_px * (1.0 + org * 0.36));
                    if eff_dist > 1.25 {
                        continue;
                    }
                    let idx = y * w + x;
                    let t = (1.0 - eff_dist).max(0.0);

                    match item.kind {
                        WonderKind::ShatteredLands => {
                            let c1 = noise_ridge.ridged(nx * 12.5, ny * 12.5, 4, 0.6, 2.2);
                            let c2 = noise_ridge.ridged(nx * 7.2 + 4.1, ny * 7.2 - 2.8, 3, 0.55, 2.1);
                            let fissure = c1.max(c2 * 0.9);
                            let inf = t.powf(0.65) * power;
                            if fissure > 0.63 {
                                let depth = (fissure - 0.63) / 0.37;
                                self.elevation[idx] = (sea - 0.04 - depth * 0.28 * inf).max(0.02);
                                self.wonder_mask[idx] = 2;
                                self.wonder_power[idx] = self.wonder_power[idx].max(depth * inf);
                            } else {
                                self.elevation[idx] = (self.elevation[idx].max(sea + 0.025) + 0.10 * inf).min(1.0);
                            }
                        }
                        WonderKind::ArcaneMaelstrom => {
                            let spiral = (eff_dist * 14.0 - angle * 3.0 + org * 2.5).sin();
                            if eff_dist < 0.72 {
                                let plunge = (1.0 - eff_dist / 0.72).powf(1.3) * 0.50 * power;
                                self.elevation[idx] = (sea - 0.10 - plunge + spiral * 0.025).max(0.01);
                                self.wonder_mask[idx] = 3;
                                self.wonder_power[idx] = self.wonder_power[idx].max((1.0 - eff_dist / 0.72) * power);
                            } else if eff_dist < 1.08 {
                                let rim = (((eff_dist - 0.72) / 0.36) * std::f32::consts::PI).sin();
                                let jag = noise_ridge.ridged(nx * 10.0, ny * 10.0, 3, 0.55, 2.1);
                                self.elevation[idx] = (self.elevation[idx].max(sea + 0.02) + rim * jag * 0.26 * power).min(1.0);
                            }
                        }
                        WonderKind::CelestialSpire => {
                            let star = 0.65 + 0.35 * (angle * 7.0 + org * 3.5).cos();
                            let spire = t.powf(1.45) * power * star;
                            let detail = noise_ridge.ridged(nx * 9.0, ny * 9.0, 4, 0.55, 2.1);
                            self.elevation[idx] = (self.elevation[idx].max(sea + 0.02) + spire * (0.55 + detail * 0.35)).min(1.0);
                        }
                        WonderKind::ImpactCrater => {
                            if eff_dist < 0.78 {
                                let bowl = (1.0 - (eff_dist / 0.78).powi(2)) * 0.22 * power;
                                let central_peak = if eff_dist < 0.18 {
                                    (1.0 - eff_dist / 0.18) * 0.12 * power
                                } else {
                                    0.0
                                };
                                self.elevation[idx] = (self.elevation[idx] - bowl + central_peak).max(0.02);
                            } else if eff_dist < 1.08 {
                                let ejecta = (((eff_dist - 0.78) / 0.30) * std::f32::consts::PI).sin();
                                self.elevation[idx] = (self.elevation[idx] + ejecta * 0.11 * power).min(1.0);
                            }
                        }
                        WonderKind::SkyIslands => {}
                    }
                }
            }
        }
    }

    fn count_major_landmasses(&self) -> usize {
        let w = self.width;
        let h = self.height;
        let size = w * h;
        let mut seen = vec![0u8; size];
        let mut queue = Vec::with_capacity(size / 4);
        let min_pixels = (size as f32 * 0.016) as usize;
        let mut major = 0usize;

        for i in 0..size {
            if seen[i] != 0 || self.is_ocean[i] != 0 {
                continue;
            }
            queue.clear();
            seen[i] = 1;
            queue.push(i);
            let mut head = 0;
            while head < queue.len() {
                let curr = queue[head];
                head += 1;
                let cx = curr % w;
                let cy = curr / w;
                if cx > 0 && seen[curr - 1] == 0 && self.is_ocean[curr - 1] == 0 {
                    seen[curr - 1] = 1;
                    queue.push(curr - 1);
                }
                if cx + 1 < w && seen[curr + 1] == 0 && self.is_ocean[curr + 1] == 0 {
                    seen[curr + 1] = 1;
                    queue.push(curr + 1);
                }
                if cy > 0 && seen[curr - w] == 0 && self.is_ocean[curr - w] == 0 {
                    seen[curr - w] = 1;
                    queue.push(curr - w);
                }
                if cy + 1 < h && seen[curr + w] == 0 && self.is_ocean[curr + w] == 0 {
                    seen[curr + w] = 1;
                    queue.push(curr + w);
                }
            }
            if queue.len() >= min_pixels {
                major += 1;
            }
        }
        major
    }

    fn classify_biome(&self, idx: usize, params: &WorldParams) -> u8 {
        if self.sky_island_mask[idx] > 0 {
            return 37;
        }
        let e = self.elevation[idx];
        let sea = self.sea_level;
        let tc = self.temp_celsius[idx];
        let moist = self.moisture[idx];
        let flow = self.river_flow[idx];
        let reg = self.fantasy_region_mask[idx];
        let reg_str = self.fantasy_region_strength[idx];

        if self.is_ocean[idx] != 0 {
            if params.molten_seas {
                return 26;
            }
            if self.ice_cover[idx] > 0.38 {
                return 5;
            }
            if self.reef_mask[idx] > 0.25 {
                return 4;
            }
            let depth = (sea - e) / sea.max(0.01);
            if depth > 0.62 {
                return 0;
            }
            if depth > 0.34 {
                return 1;
            }
            if depth > 0.09 {
                return 2;
            }
            return 3;
        }

        if self.is_lake[idx] != 0 {
            if reg == 6 && reg_str > 0.35 {
                return 35;
            }
            if reg == 5 && reg_str > 0.45 {
                return 34;
            }
            if reg == 1 && reg_str > 0.40 {
                return 29;
            }
            return 6;
        }

        if reg > 0 && reg_str > 0.35 {
            return match FantasyRegion::from_code(reg) {
                FantasyRegion::DeadLands => if flow > 0.50 { 29 } else { 28 },
                FantasyRegion::EnchantedForest => if flow > 0.60 { 7 } else { 30 },
                FantasyRegion::CrystalDesert => 31,
                FantasyRegion::CursedSwamp => 32,
                FantasyRegion::VolcanicAsh => if flow > 0.50 || (reg_str > 0.85 && e > sea + 0.22) { 34 } else { 33 },
                FantasyRegion::EternalFrost => 35,
                FantasyRegion::BlessedPlains => if flow > 0.55 { 7 } else { 36 },
                FantasyRegion::UrbanMetropolis => 27,
                FantasyRegion::Erase => 10,
            };
        }

        let alt = ((e - sea) / (1.0 - sea).max(0.01)).max(0.0);
        if params.urbanization > 0.05 && alt < 0.25 && tc > -8.0 && (alt < 0.05 || flow > 0.35 || params.urbanization > 0.7) {
            let city_hash = ((idx.wrapping_mul(2654435761)) & 1023) as f32 / 1024.0;
            if city_hash < params.urbanization * 0.85 {
                return 27;
            }
        }

        if flow > 0.60 {
            return 7;
        }
        if self.ice_cover[idx] > 0.5 || (tc < -4.0 && moist > 0.16 && alt > 0.22) {
            return 25;
        }
        if alt > 0.60 {
            return 24;
        }
        if alt > 0.38 {
            return 23;
        }
        if self.slope[idx] > 0.72 && alt > 0.12 {
            return 22;
        }
        if alt > 0.24 {
            return if moist < 0.28 { 14 } else { 21 };
        }
        if alt < 0.016 && tc > 2.0 {
            return 8;
        }
        if alt < 0.10 && self.sediment[idx] > 0.55 && tc > 4.0 && moist > 0.35 {
            return 9;
        }
        if tc < -2.0 {
            return 20;
        }
        if tc < 8.0 {
            if moist < 0.24 {
                return 14;
            }
            if moist < 0.48 {
                return 13;
            }
            return 19;
        }
        if tc < 21.0 {
            if moist < 0.21 {
                return 14;
            }
            if moist < 0.38 {
                return 13;
            }
            if moist < 0.56 {
                return 10;
            }
            if moist < 0.78 {
                return 11;
            }
            return 12;
        }
        if moist < 0.23 {
            return 15;
        }
        if moist < 0.46 {
            return 16;
        }
        if moist < 0.72 {
            return 17;
        }
        18
    }

    pub fn probe_at(&self, norm_x: f32, norm_y: f32) -> CellProbe {
        let x = ((norm_x.clamp(0.0, 0.9999)) * self.width as f32) as usize;
        let y = ((norm_y.clamp(0.0, 0.9999)) * self.height as f32) as usize;
        let idx = y * self.width + x;

        let lon_deg = (norm_x - 0.5) * 360.0;
        let lat_deg = (0.5 - norm_y) * 180.0;
        let b_id = (self.biomes[idx] as usize).min(BIOME_NAMES.len() - 1);

        let e = self.elevation[idx];
        let sea = self.sea_level;
        let altitude_m = if self.sky_island_mask[idx] == 1 {
            2800 + (self.sky_island_elev[idx] * 2400.0).round() as i32
        } else if self.is_ocean[idx] == 0 {
            (((e - sea).max(0.0) / (1.0 - sea).max(0.01)).powf(1.22) * 8848.0).round() as i32
        } else {
            -(((sea - e).max(0.0) / sea.max(0.01)).powf(1.15) * 9200.0).round() as i32
        };

        let slope_deg = (self.slope[idx] * 0.85).atan().to_degrees();
        let pid = self.plate_id[idx] as usize;
        let plate_continental = self.plates.get(pid).map_or(false, |p| p.is_continental);
        let rainfall_mm = (self.moisture[idx].powf(1.45) * 3200.0).round() as i32;

        CellProbe {
            lat_deg,
            lon_deg,
            biome_name: BIOME_NAMES[b_id].to_string(),
            altitude_m,
            slope_deg,
            temperature_c: (self.temp_celsius[idx] * 10.0).round() / 10.0,
            rainfall_mm,
            river_flow: (self.river_flow[idx] * 100.0).round() / 100.0,
            plate_id: pid + 1,
            plate_continental,
            is_ocean: self.is_ocean[idx] != 0,
            is_lake: self.is_lake[idx] != 0,
        }
    }
}
