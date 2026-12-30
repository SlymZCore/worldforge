use crate::palette::{cell_color, scale_rgb, RenderLayer};
use rayon::prelude::*;
use world_sim::WorldSnapshot;

/// Computes packed RGB (`3 * cell_count` bytes) for the 3D WebGL2 globe,
/// with subtle baked slope shading on land for crisp mountain readability.
pub fn compute_vertex_colors(world: &WorldSnapshot, layer: RenderLayer) -> Vec<u8> {
    let n = world.mesh.cell_count();
    let mut out = vec![0u8; n * 3];

    out.par_chunks_exact_mut(3)
        .enumerate()
        .for_each(|(i, px)| {
            let mut c = cell_color(world, i, layer);
            if matches!(layer, RenderLayer::Physical | RenderLayer::Elevation) {
                let h = world.elevation.elevation_m[i];
                if h > 0.0 {
                    // Subtle NW directional relief shading on the sphere
                    let p = world.mesh.positions[i];
                    let (east, north) = p.tangent_basis();
                    let light_dir = (north - east).normalize();
                    let mut grad = 0.0f32;
                    let nbs = world.mesh.neighbors_of(i);
                    for &nb in nbs {
                        let j = nb as usize;
                        let dh = (world.elevation.elevation_m[j] - h) / 2500.0;
                        let dir = (world.mesh.positions[j] - p).normalize();
                        grad += dh * dir.dot(light_dir);
                    }
                    let shade = (1.0 - grad * 0.42).clamp(0.68, 1.24);
                    c = scale_rgb(c, shade);
                }
            }
            px[0] = c[0];
            px[1] = c[1];
            px[2] = c[2];
        });

    out
}

/// Normalized vertex displacement height (`[-0.015, +0.045]`) for subtle 3D globe relief.
pub fn compute_vertex_heights(world: &WorldSnapshot) -> Vec<f32> {
    world
        .elevation
        .elevation_m
        .par_iter()
        .map(|&h| {
            (h / 9000.0).max(-1.2) * 0.032
        })
        .collect()
}
