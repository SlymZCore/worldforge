use crate::lod::{render_lod_tile_binary, ROCK_TEX_RES, TILE_MESH_RES, TILE_TEX_RES};
use crate::palette::{lerp_rgb, RenderLayer};
use crate::terrain::{face_of, Terrain};
use image::{ImageBuffer, ImageFormat, Rgb};
use rayon::prelude::*;
use std::io::Cursor;
use world_core::math::Vec3;
use world_sim::WorldSnapshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Projection {
    Equirectangular,
    Robinson,
    Mollweide,
}

impl Projection {
    pub fn from_str(s: &str) -> Self {
        match s {
            "equirectangular" | "equirect" => Self::Equirectangular,
            "mollweide" => Self::Mollweide,
            _ => Self::Robinson,
        }
    }
}

// Robinson projection lookup table (every 5° of latitude from 0° to 90°).
const ROB_X: [f32; 19] = [
    1.0000, 0.9986, 0.9954, 0.9900, 0.9822, 0.9730, 0.9600, 0.9427, 0.9216, 0.8962, 0.8679,
    0.8350, 0.7986, 0.7597, 0.7186, 0.6732, 0.6213, 0.5722, 0.5322,
];
const ROB_Y: [f32; 19] = [
    0.0000, 0.0620, 0.1240, 0.1860, 0.2480, 0.3100, 0.3720, 0.4340, 0.4958, 0.5571, 0.6176,
    0.6769, 0.7346, 0.7903, 0.8435, 0.8936, 0.9394, 0.9761, 1.0000,
];

/// Inverse projection: maps normalized pixel `(u, v)` in `[-1, 1] x [-1, 1]` to `Some((lat_rad, lon_rad))`
/// or `None` if outside the map boundary. As on the globe seen from outside, longitudes decrease to the right.
#[inline]
fn inverse_project(proj: Projection, u: f32, v: f32) -> Option<(f32, f32)> {
    match proj {
        Projection::Equirectangular => {
            let lat = v * std::f32::consts::FRAC_PI_2;
            let lon = -u * std::f32::consts::PI;
            Some((lat, lon))
        }
        Projection::Mollweide => {
            // Ellipse: u^2 + v^2 <= 1
            let y = v;
            if y.abs() > 1.0 {
                return None;
            }
            let theta = y.asin();
            let cos_t = theta.cos();
            if cos_t.abs() < 1e-5 || u.abs() > cos_t {
                return None;
            }
            let sin_lat = ((2.0 * theta + (2.0 * theta).sin()) / std::f32::consts::PI).clamp(-1.0, 1.0);
            let lat = sin_lat.asin();
            let lon = -(u / cos_t) * std::f32::consts::PI;
            Some((lat, lon))
        }
        Projection::Robinson => {
            let ay = v.abs();
            if ay > 1.0 {
                return None;
            }
            // Binary/linear search in ROB_Y
            let mut idx = 0usize;
            while idx < 18 && ROB_Y[idx + 1] < ay {
                idx += 1;
            }
            let y0 = ROB_Y[idx];
            let y1 = ROB_Y[idx + 1];
            let frac = ((ay - y0) / (y1 - y0).max(1e-6)).clamp(0.0, 1.0);
            let lat_deg = (idx as f32 + frac) * 5.0;
            let max_x = ROB_X[idx] + (ROB_X[idx + 1] - ROB_X[idx]) * frac;
            if u.abs() > max_x {
                return None;
            }
            let lat = (lat_deg.to_radians()) * v.signum();
            let lon = -(u / max_x) * std::f32::consts::PI;
            Some((lat, lon))
        }
    }
}

/// Renders the generated spherical planet to a flat 2D map PNG in the requested projection.
pub fn render_flat_map_png(
    world: &WorldSnapshot,
    terrain: &Terrain,
    projection: Projection,
    layer: RenderLayer,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let w = width.clamp(256, 4096) as usize;
    let h = height.clamp(128, 2048) as usize;

    let bg = [11u8, 15, 24];
    // The map is cut out of the tiles of the globe, so that both show exactly the same planet.
    const LEVEL: u8 = 2;
    let side = 1u32 << LEVEL;
    let tiles: Vec<Vec<u8>> = (0..6 * side * side)
        .into_par_iter()
        .map(|k| {
            let (face, y, x) = (k / (side * side), k / side % side, k % side);
            render_lod_tile_binary(world, terrain, face as u8, LEVEL, x, y, layer)
        })
        .collect();
    let texel = |dir: Vec3| -> [u8; 3] {
        let (face, u, v) = face_of(dir);
        let split = |c: f64| {
            let c = (c.clamp(-1.0, 1.0) + 1.0) * 0.5 * f64::from(side);
            let tile = (c as u32).min(side - 1);
            (tile, ((c - f64::from(tile)) * (TILE_TEX_RES - 1) as f64).round() as usize)
        };
        let ((tx, px), (ty, py)) = (split(u), split(v));
        let tile = &tiles[((u32::from(face) * side + ty) * side + tx) as usize];
        let at = TILE_MESH_RES * TILE_MESH_RES * 4 + (py * TILE_TEX_RES + px) * 3;
        let ground = [tile[at], tile[at + 1], tile[at + 2]];
        // On the physical map, bare rock comes apart from what covers it.
        if !matches!(layer, RenderLayer::Physical) {
            return ground;
        }
        let rocks = TILE_MESH_RES * TILE_MESH_RES * 4 + TILE_TEX_RES * TILE_TEX_RES * 3 + 16;
        let at = rocks + (py / 2 * ROCK_TEX_RES + px / 2) * 4;
        match tile.get(at..at + 4) {
            Some(rock) => lerp_rgb(ground, [rock[0], rock[1], rock[2]], f32::from(rock[3]) / 255.0),
            None => ground,
        }
    };
    let mut pixels = vec![0u8; w * h * 3];

    pixels
        .par_chunks_exact_mut(w * 3)
        .enumerate()
        .for_each(|(py, row)| {
            for px in 0..w {
                let out = &mut row[px * 3..px * 3 + 3];
                let at = |dx: f32, dy: f32| {
                    let u = 2.0 * ((px as f32 + dx) / w as f32) - 1.0;
                    let v = 1.0 - 2.0 * ((py as f32 + dy) / h as f32); // +1 North, -1 South
                    inverse_project(projection, u, v)
                };
                let Some((lat, lon)) = at(0.5, 0.5) else {
                    out.copy_from_slice(&bg);
                    continue;
                };
                // Mean of a few points: a pixel of the map covers several of the globe.
                let (mut sum, mut count) = ([0u32; 3], 0u32);
                for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    if let Some((lat, lon)) = at(dx, dy) {
                        let c = texel(Vec3::from_lat_lon(lat, lon));
                        (0..3).for_each(|k| sum[k] += u32::from(c[k]));
                        count += 1;
                    }
                }
                let mut rgb = sum.map(|v| (v / count.max(1)) as u8);

                // Subtle 30° graticule lines for cartographic readability
                let lat_deg = lat.to_degrees();
                let lon_deg = lon.to_degrees();
                let on_lat = (lat_deg.rem_euclid(30.0) < 0.35) || (30.0 - lat_deg.rem_euclid(30.0) < 0.35);
                let on_lon = (lon_deg.rem_euclid(30.0) < 0.35) || (30.0 - lon_deg.rem_euclid(30.0) < 0.35);
                if on_lat || on_lon {
                    rgb = [
                        ((rgb[0] as u16 * 88 + 255 * 12) / 100) as u8,
                        ((rgb[1] as u16 * 88 + 255 * 12) / 100) as u8,
                        ((rgb[2] as u16 * 88 + 255 * 12) / 100) as u8,
                    ];
                }

                out.copy_from_slice(&rgb);
            }
        });

    // Overlay crisp wind direction arrows on flat 2D Winds maps so exported PNGs clearly show flow
    if matches!(layer, RenderLayer::Winds) {
        draw_flat_arrows(world, &world.atmo_ocean.wind_vec, 1.0, projection, &mut pixels, w, h);
    }
    if matches!(layer, RenderLayer::Currents) {
        draw_flat_arrows(world, &world.ocean.current, 25.0, projection, &mut pixels, w, h);
    }

    let img: ImageBuffer<Rgb<u8>, Vec<u8>> =
        ImageBuffer::from_raw(w as u32, h as u32, pixels).ok_or("Buffer size mismatch")?;
    let mut png_bytes = Cursor::new(Vec::with_capacity(w * h));
    img.write_to(&mut png_bytes, ImageFormat::Png)
        .map_err(|e| format!("PNG encode failed: {e}"))?;
    Ok(png_bytes.into_inner())
}

fn blend_pixel(pixels: &mut [u8], w: usize, h: usize, x: i32, y: i32, col: [u8; 3], alpha: f32) {
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
        return;
    }
    let idx = (y as usize * w + x as usize) * 3;
    let inv = 1.0 - alpha;
    pixels[idx] = (pixels[idx] as f32 * inv + col[0] as f32 * alpha).clamp(0.0, 255.0) as u8;
    pixels[idx + 1] =
        (pixels[idx + 1] as f32 * inv + col[1] as f32 * alpha).clamp(0.0, 255.0) as u8;
    pixels[idx + 2] =
        (pixels[idx + 2] as f32 * inv + col[2] as f32 * alpha).clamp(0.0, 255.0) as u8;
}

fn draw_line(
    pixels: &mut [u8],
    w: usize,
    h: usize,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    col: [u8; 3],
    alpha: f32,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
    for s in 0..=steps {
        let t = s as f32 / steps as f32;
        let x = (x0 + dx * t).round() as i32;
        let y = (y0 + dy * t).round() as i32;
        blend_pixel(pixels, w, h, x, y, col, alpha);
    }
}

/// Arrows along `field`; `gain` brings its speeds to the range of winds (~0-20).
fn draw_flat_arrows(
    world: &WorldSnapshot,
    field: &[Vec3],
    gain: f32,
    projection: Projection,
    pixels: &mut [u8],
    w: usize,
    h: usize,
) {
    let step = (w / 44).clamp(18, 48);
    let mut hint = 0usize;
    for py in (step / 2..h).step_by(step) {
        let v = 1.0 - 2.0 * ((py as f32 + 0.5) / h as f32);
        for px in (step / 2..w).step_by(step) {
            let u = 2.0 * ((px as f32 + 0.5) / w as f32) - 1.0;
            let Some((lat, lon)) = inverse_project(projection, u, v) else {
                continue;
            };
            let dir = Vec3::from_lat_lon(lat, lon);
            let (nearest, _) = world.mesh.sample_weights_from(dir, hint);
            hint = nearest;

            let wv = field[nearest] * gain;
            let spd = wv.length();
            if spd < 0.8 {
                continue;
            }
            let (east, north) = dir.tangent_basis();
            let ux = -wv.dot(east) / spd; // longitudes decrease to the right
            let uy = -wv.dot(north) / spd; // screen Y goes down

            let len = (step as f32 * (0.28 + 0.44 * (spd / 18.0).clamp(0.0, 1.0))).clamp(6.0, 22.0);
            let cx = px as f32;
            let cy = py as f32;
            let x0 = cx - ux * len * 0.45;
            let y0 = cy - uy * len * 0.45;
            let x1 = cx + ux * len * 0.55;
            let y1 = cy + uy * len * 0.55;

            let alpha = (0.45 + 0.45 * (spd / 16.0).clamp(0.0, 1.0)).clamp(0.45, 0.90);
            let col = [245, 250, 255];
            draw_line(pixels, w, h, x0, y0, x1, y1, col, alpha);

            // Arrowhead wings
            let head = (len * 0.36).clamp(3.0, 7.0);
            let wing1_x = x1 - (ux * 0.82 - uy * 0.57) * head;
            let wing1_y = y1 - (uy * 0.82 + ux * 0.57) * head;
            let wing2_x = x1 - (ux * 0.82 + uy * 0.57) * head;
            let wing2_y = y1 - (uy * 0.82 - ux * 0.57) * head;
            draw_line(pixels, w, h, x1, y1, wing1_x, wing1_y, col, alpha);
            draw_line(pixels, w, h, x1, y1, wing2_x, wing2_y, col, alpha);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_core::WorldParams;
    use world_sim::WorldPipeline;

    #[test]
    fn renders_all_three_flat_projections_as_valid_png() {
        let mut pipe = WorldPipeline::new();
        let mut params = WorldParams::default();
        params.mesh.subdivision = 4;
        let world = pipe.generate(params);

        for proj in [
            Projection::Equirectangular,
            Projection::Robinson,
            Projection::Mollweide,
        ] {
            let png = render_flat_map_png(&world, &Terrain::new(&world), proj, RenderLayer::Physical, 320, 160).unwrap();
            // PNG magic header
            assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        }
    }

    #[test]
    fn layers_show_plain_areas() {
        let mut params = WorldParams::default();
        params.mesh.subdivision = 4;
        let world = WorldPipeline::new().generate(params);
        let terrain = Terrain::new(&world);
        // Not the rocks, a true mosaic.
        for layer in ["plates", "elevation", "biomes", "temperature"] {
            let png = render_flat_map_png(&world, &terrain, Projection::Equirectangular, RenderLayer::from_str(layer), 512, 256).unwrap();
            let map = image::load_from_memory(&png).unwrap().to_rgb8();
            // Pixels unlike the next one, away from the poles
            let far = |x: u32, y: u32| (0..3).map(|c| map.get_pixel(x, y)[c].abs_diff(map.get_pixel(x + 1, y)[c]) as u32).sum::<u32>() > 60;
            let count = (40..216).flat_map(|y| (0..511).map(move |x| (x, y))).filter(|&(x, y)| far(x, y)).count();
            let share = count as f32 / (176.0 * 511.0);
            assert!(share < 0.12, "{layer}: {share} of the pixels are noise");
        }
    }
}
