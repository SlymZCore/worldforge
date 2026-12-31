//! Rocks of each cell: plate tectonics decides which pile of rocks lies under a region.

use crate::refine::BROAD_RAD;
use rayon::prelude::*;
use world_core::math::{smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::rock::{RockTables, SUITES};
use world_core::{BoundaryType, ElevationState, SphereMesh, Suite, TectonicState, WorldSeed};

/// Rocks of the world.
#[derive(Clone, Debug)]
pub struct GeologyState {
    pub suite: Vec<Suite>,
}

pub fn run_geology(mesh: &SphereMesh, seed: WorldSeed, tec: &TectonicState, raw: &ElevationState) -> GeologyState {
    let noise = Noise3D::new(seed.stage_u64("geology"));
    let suite = (0..mesh.cell_count()).into_par_iter().map(|i| pick(mesh, &noise, tec, raw, i)).collect();
    GeologyState { suite }
}

fn pick(mesh: &SphereMesh, noise: &Noise3D, tec: &TectonicState, raw: &ElevationState, i: usize) -> Suite {
    use BoundaryType as B;
    let p = mesh.positions[i];
    // Three independent fields in about [-1, 1]: provinces are 1000 to 2000 km wide.
    let field = |o: Vec3, f: f32| (noise.fbm(p + o, 3, f, 2.1, 0.5) * 2.6).clamp(-1.0, 1.0);
    let (a, b, c) = (field(Vec3::new(2.3, 9.1, 4.7), 4.0), field(Vec3::new(7.9, 1.2, 8.8), 4.6), field(Vec3::new(5.1, 6.6, 0.4), 9.0));
    // Fine cells show how ragged the limits of provinces are.
    let ragged = |o: Vec3| if mesh.avg_edge_rad < BROAD_RAD { noise.fbm(p + o, 4, 36.0, 2.1, 0.6) } else { 0.0 };
    let (a, b, c) = (a + 0.7 * ragged(Vec3::new(1.4, 3.9, 7.2)), b + 0.7 * ragged(Vec3::new(8.6, 5.5, 2.7)), c + 0.7 * ragged(Vec3::new(4.1, 0.8, 9.3)));
    let (h, border) = (raw.elevation_m[i], tec.boundary_type[i]);

    if !tec.is_continental[i] {
        return if tec.hotspot_lift_m[i] > 180.0 {
            Suite::FloodBasalt
        } else if h > 0.0 && matches!(border, B::SubductionOceanic | B::SubductionContinental) {
            Suite::VolcanicArc
        } else if h > 0.0 {
            if c > 0.25 { Suite::CarbonatePlatform } else { Suite::VolcanicArc }
        } else {
            Suite::OceanFloor
        };
    }
    if tec.hotspot_lift_m[i] > 320.0 + 200.0 * c {
        return Suite::FloodBasalt;
    }

    let stray = 1.0 + 1.2 * ragged(Vec3::new(6.4, 7.7, 1.9));
    let (young, belt_km) = (tec.orogeny_lift_m[i] * stray, tec.belt_dist_km[i] * stray);
    match border {
        // Slices of the vanished ocean floor are pinched along the suture.
        B::Collision if young > 500.0 && belt_km < 90.0 && c > 0.30 => return Suite::Ophiolite,
        B::Collision if young > 1500.0 + 500.0 * c => return if a > 0.45 { Suite::Batholith } else { Suite::MetamorphicCore },
        B::Collision if young > 260.0 => return Suite::FoldBelt,
        B::SubductionContinental if !tec.subducting[i] && young > 1300.0 + 500.0 * c => {
            return if a > -0.05 { Suite::VolcanicArc } else { Suite::Batholith };
        }
        B::SubductionContinental if young > 260.0 => return if b > 0.35 { Suite::VolcanicArc } else { Suite::FoldBelt },
        B::SubductionOceanic if young > 200.0 => return Suite::VolcanicArc,
        B::ContinentalRift if tec.boundary_stress[i] < -0.10 => return if a > 0.45 { Suite::FloodBasalt } else { Suite::Rift },
        _ => {}
    }
    // Mountains of older collisions, long inactive
    if young > 700.0 + 300.0 * c {
        return if b > 0.0 { Suite::FoldBelt } else { Suite::MetamorphicCore };
    }
    let ancient = tec.paleo_relief_m[i] * stray + 0.5 * young;
    if ancient > 850.0 + 300.0 * c {
        return if a > 0.40 { Suite::Batholith } else if b > 0.45 { Suite::FoldBelt } else { Suite::OldMassif };
    }

    // Stable interiors: old lavas, bare shields, or the seas & deserts that once covered them.
    if a > 0.72 {
        return Suite::FloodBasalt;
    }
    let old = smoothstep(600.0, 2200.0, tec.crust_age_myr[i]);
    if b + 0.45 * old > 0.62 {
        return Suite::Shield;
    }
    // Evaporites come from shallow seas dried by the sun of the subtropics.
    let lat = mesh.lats[i].abs().to_degrees();
    let dry_belt = smoothstep(8.0, 18.0, lat) * (1.0 - smoothstep(36.0, 48.0, lat));
    if c + 0.35 * dry_belt > 0.72 {
        return Suite::EvaporiteBasin;
    }
    let low = 1.0 - smoothstep(150.0, 500.0, h);
    if a < -0.10 - 0.25 * (1.0 - low) {
        return if c < -0.05 && low > 0.4 { Suite::ChalkBasin } else { Suite::CarbonatePlatform };
    }
    if c < -0.32 { Suite::CoalBasin } else { Suite::SandstonePlatform }
}

/// Erodibility & stable slope of the ground of a cell once `worn_m` of rock are gone, 1 being the
/// average of all rocks. Cells are tens of km wide: they average a few hundred meters of beds.
#[derive(Clone, Copy)]
pub struct Wear {
    pub erodibility: f32,
    pub stability: f32,
}

pub fn wear(tables: &RockTables, suite: Suite, worn_m: f32, moisture: f32) -> Wear {
    let rock = tables.blend(suite, worn_m, 320.0);
    // Rain dissolves salt, gypsum & limestone.
    let soluble = matches!(suite, Suite::EvaporiteBasin) as u8 as f32 * 0.8 + matches!(suite, Suite::CarbonatePlatform | Suite::ChalkBasin) as u8 as f32 * 0.35;
    let erodibility = (rock.erodibility / 0.95).powf(0.75) * (1.0 + soluble * smoothstep(0.25, 0.7, moisture));
    Wear { erodibility, stability: (rock.talus / 1.30).powf(0.5) }
}

/// Share of each suite around a point, from the weights of its cells.
#[inline]
pub fn shares(geology: &GeologyState, weights: &[(usize, f32)]) -> [f32; SUITES] {
    let mut out = [0.0f32; SUITES];
    for &(i, w) in weights {
        out[geology.suite[i] as usize] += w;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorldPipeline;
    use world_core::WorldParams;

    fn world() -> crate::WorldSnapshot {
        let mut p = WorldParams::default();
        p.mesh.subdivision = 6;
        WorldPipeline::new().generate(p)
    }

    #[test]
    fn continents_hold_many_rock_provinces() {
        let w = world();
        let land: Vec<usize> = (0..w.mesh.cell_count()).filter(|&i| w.elevation.elevation_m[i] > 0.0).collect();
        let mut kinds = 0;
        for s in Suite::ALL {
            let share = land.iter().filter(|&&i| w.geology.suite[i] == s).count() as f32 / land.len() as f32;
            println!("{:28} {:5.1} %", s.label_fr(), 100.0 * share);
            kinds += (share > 0.004) as usize;
            assert!(share < 0.40, "{s:?} covers {share} of the land");
        }
        assert!(kinds >= 11, "Only {kinds} provinces on land");
    }

    #[test]
    fn soft_rocks_lose_more_height_than_hard_ones() {
        let t = RockTables::get();
        let hard = wear(t, Suite::Shield, 100.0, 0.5);
        let soft = wear(t, Suite::EvaporiteBasin, 100.0, 0.5);
        assert!(soft.erodibility > 2.0 * hard.erodibility && hard.stability > soft.stability);
    }
}
