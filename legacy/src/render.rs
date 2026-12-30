//! `planetgen`-Inspired Multi-Layer Cartographic Renderer (`rayon` -> PNG / RGBA)
//!
//! Renders:
//! - Satellite Natural View with fine multi-scale ground mottling, exposed cliff strata on steep slopes,
//!   valley/riparian greening, fractured polar sea-ice floes, coral lagoons, molten lava glow, bioluminescence & cities!
//! - Hypsometric Relief (`map.wgsl`), Tectonic Plates & Fault Stress (`map.wgsl`), Temperature, Precipitation,
//!   Biomes & Fantasy Regions, Watersheds/Erosion, Cartographic Parchment, and 16/8-bit Heightmap!

use rayon::prelude::*;

use crate::model::{DisplayLayer, MapProjection, RenderOptions, WorldParams};
use crate::worldgen::WorldGenerator;

pub fn render_map_png(gen: &WorldGenerator, params: &WorldParams, opts: &RenderOptions) -> Vec<u8> {
    let rgba = render_map_rgba(gen, params, opts);
    let mut png_bytes = Vec::with_capacity(gen.width * gen.height);
    if let Some(img) = image::RgbaImage::from_raw(gen.width as u32, gen.height as u32, rgba) {
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        let _ = img.write_to(&mut cursor, image::ImageFormat::Png);
    }
    png_bytes
}

pub fn render_map_rgba(gen: &WorldGenerator, params: &WorldParams, opts: &RenderOptions) -> Vec<u8> {
    let w = gen.width;
    let h = gen.height;
    let sea = gen.sea_level;
    let pal = &params.palette;
    let mut rgba = vec![0u8; w * h * 4];

    // North-West illumination vector (matches `planetgen` `map.wgsl`: normalize(-0.55, -0.60, 0.58))
    let lx = -0.55f32;
    let ly = -0.60f32;
    let lz = 0.58f32;
    let bump_scale = params.bump.clamp(0.1, 3.0) * 32.0;
    let opacity = opts.layer_opacity.clamp(0.15, 1.0);

    rgba.par_chunks_mut(w * 4).enumerate().for_each(|(out_y, row_px)| {
        // Handle Equirectangular vs Mercator projection sampling!
        let src_y_f = match opts.projection {
            MapProjection::Equirectangular => out_y as f32,
            MapProjection::Mercator => {
                // Clipped at ~81° latitude like printed Mercator world maps (`map.wgsl`)
                let max_merc = 2.45f32;
                let ym = (0.5 - (out_y as f32 + 0.5) / h as f32) * 2.0 * max_merc;
                let lat = 2.0 * ym.exp().atan() - std::f32::consts::FRAC_PI_2;
                ((0.5 - lat / std::f32::consts::PI) * h as f32).clamp(0.0, (h - 1) as f32)
            }
        };
        let y = (src_y_f.round() as usize).min(h - 1);
        let ym1 = y.saturating_sub(1);
        let yp1 = (y + 1).min(h - 1);

        for x in 0..w {
            let xm1 = x.saturating_sub(1);
            let xp1 = (x + 1).min(w - 1);
            let idx = y * w + x;
            let p = x * 4;

            let e = gen.elevation[idx];
            let is_land = gen.is_ocean[idx] == 0;
            let is_lake = gen.is_lake[idx] != 0;
            let alt = if is_land {
                ((e - sea) / (1.0 - sea).max(0.01)).max(0.0)
            } else {
                0.0
            };

            // Compute Normal & North-West Hillshade (`map.wgsl` keeps water surface flat in Satellite & Plates modes!)
            let (he, hw, hn, hs) = if (!is_land || is_lake) && opts.layer != DisplayLayer::ReliefHypsometric {
                (e, e, e, e)
            } else {
                (
                    gen.elevation[y * w + xp1],
                    gen.elevation[y * w + xm1],
                    gen.elevation[ym1 * w + x],
                    gen.elevation[yp1 * w + x],
                )
            };

            let dedx = (he - hw) * bump_scale;
            let dedy = (hs - hn) * bump_scale;
            let inv_n = 1.0 / (dedx * dedx + dedy * dedy + 1.0).sqrt();
            let nx = -dedx * inv_n;
            let ny = -dedy * inv_n;
            let nz = inv_n;
            let dot = (nx * lx + ny * ly + nz * lz).max(0.0);

            // Base Satellite Color (always computed so thematic layers can blend over it via `layer_opacity`, just like `planetgen`!)
            let (mut sat_r, mut sat_g, mut sat_b) =
                compute_satellite_pixel(gen, params, pal, x, y, idx, e, sea, alt, is_land, is_lake, ny);

            // Apply Hillshading to Satellite base
            if opts.hillshade && is_land && !is_lake && gen.sky_island_mask[idx] == 0 {
                let shade = 1.0 + (dot - 0.56) * 0.88;
                let warm = (dot - 0.56) * 11.0;
                sat_r = sat_r * shade + warm;
                sat_g = sat_g * shade + warm * 0.4;
                sat_b = sat_b * shade - warm * 0.5;
            }

            // Overlay Rivers on Satellite
            if is_land && !is_lake && gen.river_flow[idx] > 0.0 && gen.sky_island_mask[idx] == 0 {
                let flow = (gen.river_flow[idx] * 0.56).min(1.0);
                let rc = if params.molten_seas || (gen.fantasy_region_mask[idx] == 5 && gen.fantasy_region_strength[idx] > 0.4) {
                    [246.0, 96.0, 28.0]
                } else if gen.fantasy_region_mask[idx] == 1 && gen.fantasy_region_strength[idx] > 0.4 {
                    [62.0, 78.0, 74.0]
                } else {
                    [
                        pal.shallow_sea[0] as f32 * 0.72,
                        pal.shallow_sea[1] as f32 * 0.82,
                        pal.shallow_sea[2] as f32 * 0.96,
                    ]
                };
                sat_r = sat_r * (1.0 - flow) + rc[0] * flow;
                sat_g = sat_g * (1.0 - flow) + rc[1] * flow;
                sat_b = sat_b * (1.0 - flow) + rc[2] * flow;
            }

            // Select or Blend Active Display Layer
            let (mut r, mut g, mut b) = match opts.layer {
                DisplayLayer::Satellite => (sat_r, sat_g, sat_b),
                DisplayLayer::HeightmapGrayscale => {
                    let v = (e * 255.0).round();
                    (v, v, v)
                }
                DisplayLayer::ReliefHypsometric => {
                    let (mut hr, mut hg, mut hb) = if !is_land {
                        let depth = ((sea - e) / sea.max(0.01)).clamp(0.0, 1.0);
                        let t = depth.sqrt();
                        (158.0 * (1.0 - t) + 15.0 * t, 204.0 * (1.0 - t) + 41.0 * t, 235.0 * (1.0 - t) + 97.0 * t)
                    } else if is_lake {
                        (62.0, 148.0, 206.0)
                    } else {
                        sample_hypsometric(alt)
                    };
                    if opts.hillshade && !is_lake {
                        let b_sh = if is_land { 0.85 } else { 0.42 };
                        let sh = 1.0 + (dot - 0.56) * b_sh;
                        hr *= sh;
                        hg *= sh;
                        hb *= sh;
                    }
                    blend_rgb((sat_r, sat_g, sat_b), (hr, hg, hb), opacity)
                }
                DisplayLayer::TectonicPlates => {
                    let pid = gen.plate_id[idx] as f32;
                    let h1 = ((pid * 127.1 + 31.7).sin() * 43758.5453).fract().abs();
                    let h2 = (((pid + 7.3) * 127.1 + 31.7).sin() * 43758.5453).fract().abs();
                    let h3 = (((pid + 13.1) * 127.1 + 31.7).sin() * 43758.5453).fract().abs();
                    let lum = sat_r * 0.2126 + sat_g * 0.7152 + sat_b * 0.0722;
                    let mut pr = (lum * 1.08 + 10.0) * 0.56 + (85.0 + 155.0 * h1) * 0.44;
                    let mut pg = (lum * 1.08 + 10.0) * 0.56 + (85.0 + 155.0 * h2) * 0.44;
                    let mut pb = (lum * 1.08 + 10.0) * 0.56 + (85.0 + 155.0 * h3) * 0.44;

                    let p_cur = gen.plate_id[idx];
                    let edge = gen.plate_id[y * w + xp1] != p_cur
                        || gen.plate_id[y * w + xm1] != p_cur
                        || gen.plate_id[yp1 * w + x] != p_cur
                        || gen.plate_id[ym1 * w + x] != p_cur;
                    if edge {
                        let conv = gen.tectonic_stress[idx];
                        if conv > 0.08 {
                            pr = 255.0;
                            pg = 46.0;
                            pb = 32.0; // Red = Convergent collision / subduction
                        } else if conv < -0.08 {
                            pr = 38.0;
                            pg = 204.0;
                            pb = 255.0; // Cyan = Divergent ridge / rift
                        } else {
                            pr = 255.0;
                            pg = 216.0;
                            pb = 52.0; // Yellow = Transform fault
                        }
                    }
                    blend_rgb((sat_r, sat_g, sat_b), (pr, pg, pb), opacity)
                }
                DisplayLayer::Temperature => {
                    let tc = gen.temp_celsius[idx];
                    let t_col = sample_temperature_ramp(tc);
                    let lum = (0.72 + (dot - 0.55) * 0.45).clamp(0.45, 1.25);
                    let (mut tr, mut tg, mut tb) = (t_col.0 * lum, t_col.1 * lum, t_col.2 * lum);
                    if !is_land {
                        tr *= 0.78;
                        tg *= 0.80;
                        tb *= 0.86;
                    }
                    blend_rgb((sat_r, sat_g, sat_b), (tr, tg, tb), opacity)
                }
                DisplayLayer::PrecipitationWinds => {
                    let (rr, rg, rb) = if !is_land {
                        (18.0, 32.0, 56.0)
                    } else {
                        sample_rain_ramp(gen.moisture[idx])
                    };
                    let sh = if is_land { 0.85 + (dot - 0.55) * 0.45 } else { 1.0 };
                    blend_rgb((sat_r, sat_g, sat_b), (rr * sh, rg * sh, rb * sh), opacity)
                }
                DisplayLayer::BiomesAndFantasy => {
                    let bc = discrete_biome_color(gen.biomes[idx]);
                    let sh = if is_land && !is_lake { 0.86 + (dot - 0.55) * 0.55 } else { 1.0 };
                    blend_rgb((sat_r, sat_g, sat_b), (bc[0] as f32 * sh, bc[1] as f32 * sh, bc[2] as f32 * sh), opacity)
                }
                DisplayLayer::WatershedsErosion => {
                    let (er, eg, eb) = if !is_land {
                        (14.0, 24.0, 42.0)
                    } else if is_lake || gen.river_flow[idx] > 0.25 {
                        (42.0, 188.0, 248.0)
                    } else {
                        let sed = (gen.sediment[idx] * 0.35).min(1.0);
                        let slp = (gen.slope[idx] * 1.1).min(1.0);
                        (45.0 + slp * 195.0, 52.0 + sed * 175.0, 62.0 + (1.0 - slp) * 40.0)
                    };
                    blend_rgb((sat_r, sat_g, sat_b), (er, eg, eb), opacity)
                }
                DisplayLayer::FantasyParchment => {
                    let grain = ((((x as u32).wrapping_mul(73856093)) ^ ((y as u32).wrapping_mul(19349663))) & 15) as f32 - 7.0;
                    let (mut fr, mut fg, mut fb) = if !is_land {
                        let depth = (sea - e) / sea.max(0.01);
                        let mut cr = 186.0 + grain * 0.5;
                        let mut cg = 196.0 + grain * 0.4;
                        let mut cb = 188.0 + grain * 0.3;
                        if depth < 0.085 && (depth * 230.0).sin() > 0.62 {
                            cr -= 18.0;
                            cg -= 18.0;
                            cb -= 15.0;
                        }
                        (cr, cg, cb)
                    } else if is_lake || gen.river_flow[idx] > 0.45 {
                        (134.0, 162.0, 168.0)
                    } else {
                        let m = gen.moisture[idx];
                        (
                            222.0 - m * 58.0 + grain * 0.6,
                            202.0 - m * 24.0 + grain * 0.5,
                            154.0 - m * 32.0 + grain * 0.4,
                        )
                    };
                    if opts.hillshade && is_land && !is_lake {
                        let sh = 1.0 + (dot - 0.56) * 0.65;
                        fr *= sh;
                        fg *= sh;
                        fb *= sh;
                    }
                    // Inked coastline in Parchment mode
                    if is_land {
                        let coast = gen.is_ocean[y * w + xp1] != 0
                            || gen.is_ocean[y * w + xm1] != 0
                            || gen.is_ocean[yp1 * w + x] != 0
                            || gen.is_ocean[ym1 * w + x] != 0;
                        if coast {
                            fr = 68.0;
                            fg = 52.0;
                            fb = 36.0;
                        }
                    }
                    blend_rgb((sat_r, sat_g, sat_b), (fr, fg, fb), opacity)
                }
            };

            // Sky Island Shadow & Floating Archipelagos
            if opts.layer != DisplayLayer::HeightmapGrayscale {
                if gen.sky_shadow[idx] > 0.0 && gen.sky_island_mask[idx] == 0 {
                    let sh = 1.0 - gen.sky_shadow[idx];
                    r *= sh;
                    g *= sh;
                    b *= sh * 1.06;
                }
                let sky = gen.sky_island_mask[idx];
                if sky > 0 {
                    if sky == 3 {
                        let mist = gen.sky_island_elev[idx] * 0.75;
                        r = r * (1.0 - mist) + 218.0 * mist;
                        g = g * (1.0 - mist) + 244.0 * mist;
                        b = b * (1.0 - mist) + 255.0 * mist;
                    } else {
                        let s_elev = gen.sky_island_elev[idx];
                        let dsdx = (gen.sky_island_elev[y * w + xp1] - gen.sky_island_elev[y * w + xm1]) * 26.0;
                        let dsdy = (gen.sky_island_elev[yp1 * w + x] - gen.sky_island_elev[ym1 * w + x]) * 26.0;
                        let inv = 1.0 / (dsdx * dsdx + dsdy * dsdy + 1.0).sqrt();
                        let s_dot = ((-dsdx * lx - dsdy * ly + lz) * inv).max(0.0);
                        let shade = 0.72 + s_dot * 0.62;
                        if sky == 1 {
                            r = (104.0 + (s_elev - 0.5) * 40.0) * shade;
                            g = (176.0 + (s_elev - 0.5) * 35.0) * shade;
                            b = (122.0 + (s_elev - 0.5) * 35.0) * shade;
                            if gen.sky_island_mask[ym1 * w + x] == 0 || gen.sky_island_mask[y * w + xm1] == 0 {
                                r += 36.0;
                                g += 40.0;
                                b += 36.0;
                            }
                        } else {
                            r = 112.0 * shade * 0.76;
                            g = 106.0 * shade * 0.76;
                            b = 118.0 * shade * 0.80;
                        }
                    }
                }
            }

            // Optional Topographic Contours
            if opts.contours && is_land && !is_lake && opts.layer != DisplayLayer::HeightmapGrayscale {
                let steps = 14.0;
                let band = (alt * steps).floor() as i32;
                let band_r = ((((gen.elevation[y * w + xp1] - sea) / (1.0 - sea).max(0.01)).max(0.0)) * steps).floor() as i32;
                let band_d = ((((gen.elevation[yp1 * w + x] - sea) / (1.0 - sea).max(0.01)).max(0.0)) * steps).floor() as i32;
                if band != band_r || band != band_d {
                    r *= 0.74;
                    g *= 0.74;
                    b *= 0.74;
                }
            }

            // Optional Crisp Coastline Outline
            if opts.coast_outline && is_land && opts.layer != DisplayLayer::HeightmapGrayscale && gen.sky_island_mask[idx] == 0 {
                let coast = gen.is_ocean[y * w + xm1] != 0
                    || gen.is_ocean[y * w + xp1] != 0
                    || gen.is_ocean[ym1 * w + x] != 0
                    || gen.is_ocean[yp1 * w + x] != 0;
                if coast {
                    r *= 0.66;
                    g *= 0.68;
                    b *= 0.74;
                }
            }

            // Optional Plate Fault Overlay on any view
            if opts.show_plates_overlay && opts.layer != DisplayLayer::TectonicPlates {
                let p_cur = gen.plate_id[idx];
                if gen.plate_id[y * w + xp1] != p_cur || gen.plate_id[yp1 * w + x] != p_cur {
                    let conv = gen.tectonic_stress[idx];
                    if conv > 0.08 {
                        r = 255.0;
                        g = 68.0;
                        b = 42.0;
                    } else if conv < -0.08 {
                        r = 46.0;
                        g = 212.0;
                        b = 255.0;
                    } else {
                        r = 250.0;
                        g = 214.0;
                        b = 72.0;
                    }
                }
            }

            // 15° Graticule Grid (Equator & Prime Meridian emphasized, matching `planetgen` `map.wgsl`!)
            if opts.graticule {
                let lon_deg = (x as f32 / w as f32 - 0.5) * 360.0;
                let lat_deg = (0.5 - y as f32 / h as f32) * 180.0;
                let lw_x = 360.0 / w as f32 * 0.9;
                let lw_y = 180.0 / h as f32 * 0.9;
                let fx = ((lon_deg / 15.0 + 0.5).fract().abs() - 0.5).abs() * 15.0;
                let fy = ((lat_deg / 15.0 + 0.5).fract().abs() - 0.5).abs() * 15.0;
                if fx < lw_x || fy < lw_y {
                    let alpha = if lon_deg.abs() < lw_x * 1.3 || lat_deg.abs() < lw_y * 1.3 {
                        0.46
                    } else {
                        0.22
                    };
                    r = r * (1.0 - alpha) + 255.0 * alpha;
                    g = g * (1.0 - alpha) + 255.0 * alpha;
                    b = b * (1.0 - alpha) + 255.0 * alpha;
                }
            }

            row_px[p] = r.clamp(0.0, 255.0) as u8;
            row_px[p + 1] = g.clamp(0.0, 255.0) as u8;
            row_px[p + 2] = b.clamp(0.0, 255.0) as u8;
            row_px[p + 3] = 255;
        }
    });

    rgba
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn compute_satellite_pixel(
    gen: &WorldGenerator,
    params: &WorldParams,
    pal: &crate::model::WorldPalette,
    x: usize,
    y: usize,
    idx: usize,
    e: f32,
    sea: f32,
    alt: f32,
    is_land: bool,
    is_lake: bool,
    normal_y: f32,
) -> (f32, f32, f32) {
    // Coherent multi-scale procedural mottling (eliminates synthetic smooth plastic surfaces!)
    let h_fine = ((((x as u32).wrapping_mul(374761393)).wrapping_add((y as u32).wrapping_mul(668265263))) ^ ((x * y) as u32)) & 63;
    let dapple = (h_fine as f32 / 63.0 - 0.5) * 14.0 * params.regional_variety;

    if !is_land {
        if params.molten_seas {
            let depth = ((sea - e) / sea.max(0.01)).clamp(0.0, 1.0);
            let crust = (1.0 - depth).powf(1.6);
            return (
                pal.deep_sea[0] as f32 * depth + pal.shallow_sea[0] as f32 * crust,
                pal.deep_sea[1] as f32 * depth + pal.shallow_sea[1] as f32 * crust,
                pal.deep_sea[2] as f32 * depth + pal.shallow_sea[2] as f32 * crust,
            );
        }
        if gen.wonder_mask[idx] == 3 {
            let wp = gen.wonder_power[idx];
            return (28.0 + wp * 52.0, 132.0 + wp * 88.0, 182.0 + wp * 68.0);
        }

        let depth = ((sea - e) / sea.max(0.01)).clamp(0.0, 1.0);
        let shelf_t = (depth / params.depth_fade.max(0.02)).clamp(0.0, 1.0).powf(0.68);
        let mut sr = pal.shallow_sea[0] as f32 * (1.0 - shelf_t) + pal.deep_sea[0] as f32 * shelf_t;
        let mut sg = pal.shallow_sea[1] as f32 * (1.0 - shelf_t) + pal.deep_sea[1] as f32 * shelf_t;
        let mut sb = pal.shallow_sea[2] as f32 * (1.0 - shelf_t) + pal.deep_sea[2] as f32 * shelf_t;

        // Coral reefs & turquoise lagoons!
        let reef = gen.reef_mask[idx];
        if reef > 0.02 {
            sr = sr * (1.0 - reef * 0.7) + 54.0 * (reef * 0.7);
            sg = sg * (1.0 - reef * 0.7) + 206.0 * (reef * 0.7);
            sb = sb * (1.0 - reef * 0.7) + 202.0 * (reef * 0.7);
        }

        // Bioluminescent coastal plankton bloom
        if params.bioluminescence > 0.05 && depth < 0.14 {
            let glow = (1.0 - depth / 0.14) * params.bioluminescence * 0.45;
            sr += glow * 22.0;
            sg += glow * 135.0;
            sb += glow * 165.0;
        }

        // Fractured Polar Sea-Ice Pack (`carte.png` cellular floes & drift ice!)
        let ice = gen.ice_cover[idx];
        if ice > 0.03 {
            let ir = pal.snow[0] as f32 - 8.0 + dapple * 0.5;
            let ig = pal.snow[1] as f32 - 2.0 + dapple * 0.5;
            let ib = pal.snow[2] as f32 + dapple * 0.4;
            sr = sr * (1.0 - ice) + ir * ice;
            sg = sg * (1.0 - ice) + ig * ice;
            sb = sb * (1.0 - ice) + ib * ice;
        }
        return (sr, sg, sb);
    }

    if is_lake {
        let mut lr = pal.shallow_sea[0] as f32 * 0.75 + pal.deep_sea[0] as f32 * 0.25;
        let mut lg = pal.shallow_sea[1] as f32 * 0.78 + pal.deep_sea[1] as f32 * 0.22;
        let mut lb = pal.shallow_sea[2] as f32 * 0.82 + pal.deep_sea[2] as f32 * 0.18;
        if gen.temp_celsius[idx] < -2.5 {
            lr = lr * 0.35 + pal.snow[0] as f32 * 0.65;
            lg = lg * 0.35 + pal.snow[1] as f32 * 0.65;
            lb = lb * 0.35 + pal.snow[2] as f32 * 0.65;
        }
        return (lr, lg, lb);
    }

    // LAND SURFACE: Driven by customizable `WorldPalette` + Climate + Slope Cliffs + Valley Moisture!
    let temp = gen.temperature[idx];
    let tc = gen.temp_celsius[idx];
    // `planetgen` detail: riverbanks, alluvial valleys & shaded slopes retain extra moisture!
    let valley_bonus = (gen.sediment[idx] * 0.08 + (-normal_y).max(0.0) * 0.09).min(0.20);
    let moist = (gen.moisture[idx] + valley_bonus).clamp(0.0, 1.0);

    // Dry ground color (cold steppe -> hot desert dunes)
    let hot_t = ((tc - 8.0) / 26.0).clamp(0.0, 1.0);
    let dry_r = pal.lowland_dry[0] as f32 * (1.0 - hot_t) + pal.desert[0] as f32 * hot_t;
    let dry_g = pal.lowland_dry[1] as f32 * (1.0 - hot_t) + pal.desert[1] as f32 * hot_t;
    let dry_b = pal.lowland_dry[2] as f32 * (1.0 - hot_t) + pal.desert[2] as f32 * hot_t;

    // Vegetation color (boreal/temperate -> equatorial jungle)
    let trop_t = ((tc - 16.0) / 16.0).clamp(0.0, 1.0);
    let veg_r = pal.lowland_wet[0] as f32 * (1.0 - trop_t) + pal.tropical[0] as f32 * trop_t;
    let veg_g = pal.lowland_wet[1] as f32 * (1.0 - trop_t) + pal.tropical[1] as f32 * trop_t;
    let veg_b = pal.lowland_wet[2] as f32 * (1.0 - trop_t) + pal.tropical[2] as f32 * trop_t;

    let veg_cover = ((moist - 0.17) / 0.58).clamp(0.0, 1.0);
    let v_smooth = veg_cover * veg_cover * (3.0 - 2.0 * veg_cover);
    let tree_line = ((tc + 3.0) / 11.0).clamp(0.0, 1.0);
    let eff_veg = v_smooth * (0.20 + 0.80 * tree_line);

    let mut r = dry_r * (1.0 - eff_veg) + veg_r * eff_veg + dapple;
    let mut g = dry_g * (1.0 - eff_veg) + veg_g * eff_veg + dapple * 0.9;
    let mut b = dry_b * (1.0 - eff_veg) + veg_b * eff_veg + dapple * 0.7;

    // Coastal sandy beaches & tidal flats
    if alt < 0.015 && tc > 1.0 && gen.slope[idx] < 0.32 {
        let bt = 1.0 - alt / 0.015;
        r = r * (1.0 - bt * 0.65) + pal.beach[0] as f32 * (bt * 0.65);
        g = g * (1.0 - bt * 0.65) + pal.beach[1] as f32 * (bt * 0.65);
        b = b * (1.0 - bt * 0.65) + pal.beach[2] as f32 * (bt * 0.65);
    }

    // Highland transition & Steep Cliff Exposed Rock Strata (`carve.wgsl` / `geology.wgsl`!)
    let high_t = ((alt - 0.16) / 0.24).clamp(0.0, 1.0);
    if high_t > 0.0 {
        r = r * (1.0 - high_t * 0.75) + pal.highland[0] as f32 * (high_t * 0.75);
        g = g * (1.0 - high_t * 0.75) + pal.highland[1] as f32 * (high_t * 0.75);
        b = b * (1.0 - high_t * 0.75) + pal.highland[2] as f32 * (high_t * 0.75);
    }

    let cliff_rock = ((gen.slope[idx] - 0.42) / 0.45).clamp(0.0, 1.0).max(((alt - 0.32) / 0.24).clamp(0.0, 1.0));
    if cliff_rock > 0.0 {
        // Subtle sedimentary geological strata bands by elevation!
        let strata = ((alt * 95.0).sin() * 7.0) * params.regional_variety;
        r = r * (1.0 - cliff_rock) + (pal.rock[0] as f32 + strata) * cliff_rock;
        g = g * (1.0 - cliff_rock) + (pal.rock[1] as f32 + strata * 0.8) * cliff_rock;
        b = b * (1.0 - cliff_rock) + (pal.rock[2] as f32 + strata * 0.6) * cliff_rock;
    }

    // Bioluminescent land flora
    if params.bioluminescence > 0.05 && eff_veg > 0.3 {
        let bio = params.bioluminescence * eff_veg * 0.42;
        r = r * (1.0 - bio) + 32.0 * bio;
        g = g * (1.0 - bio) + 224.0 * bio;
        b = b * (1.0 - bio) + 196.0 * bio;
    }

    // Urbanization / Ecumenopolis golden-lit districts
    if gen.biomes[idx] == 27 {
        let grid_line = ((x % 5 == 0) || (y % 5 == 0)) as u8 as f32;
        r = 108.0 + grid_line * 110.0;
        g = 104.0 + grid_line * 78.0;
        b = 112.0 + grid_line * 24.0;
    }

    // Snow & Glaciers (steep cliffs shed snow just like real alpine rock faces!)
    let snow_shed = (1.0 - ((gen.slope[idx] - 0.65) / 0.55).clamp(0.0, 0.75)).clamp(0.25, 1.0);
    let snow_t = (gen.ice_cover[idx] * snow_shed).max(if alt > 0.32 + temp * 0.44 && moist > 0.12 {
        (((alt - (0.32 + temp * 0.44)) / 0.10).clamp(0.0, 1.0)) * snow_shed
    } else {
        0.0
    });
    if snow_t > 0.02 {
        r = r * (1.0 - snow_t) + pal.snow[0] as f32 * snow_t;
        g = g * (1.0 - snow_t) + pal.snow[1] as f32 * snow_t;
        b = b * (1.0 - snow_t) + pal.snow[2] as f32 * snow_t;
    }

    // Painted Regional Fantasy Biomes (seamlessly blended with natural relief & strata!)
    let reg = gen.fantasy_region_mask[idx];
    let reg_str = gen.fantasy_region_strength[idx];
    if reg > 0 && reg_str > 0.04 {
        let blend = (reg_str * 1.15).min(1.0);
        let (fr, fg, fb) = match reg {
            1 => (84.0 + dapple * 0.6, 76.0 + dapple * 0.5, 72.0 + dapple * 0.5),   // Dead Lands
            2 => (24.0 + dapple * 0.5, 156.0 + dapple * 1.2, 124.0 + dapple * 0.9), // Enchanted Forest
            3 => {
                let glint = if h_fine > 54 { 38.0 } else { dapple };
                (164.0 + glint, 208.0 + glint, 238.0 + glint) // Crystal Desert
            }
            4 => (74.0 + dapple * 0.5, 62.0 + dapple * 0.5, 96.0 + dapple * 0.7),   // Cursed Swamp
            5 => {
                if reg_str > 0.84 && alt > 0.24 {
                    (238.0, 88.0, 32.0)
                } else {
                    (58.0 + dapple * 0.4, 46.0 + dapple * 0.3, 48.0 + dapple * 0.3)
                }
            }
            6 => (196.0, 232.0, 250.0),                                             // Eternal Frost
            7 => (208.0 + dapple * 0.6, 188.0 + dapple * 0.5, 96.0 + dapple * 0.4), // Blessed Golden Plains
            8 => {
                let ave = ((x % 4 == 0) || (y % 4 == 0)) as u8 as f32;
                (112.0 + ave * 116.0, 106.0 + ave * 82.0, 114.0 + ave * 26.0)
            }
            _ => (r, g, b),
        };
        r = r * (1.0 - blend) + fr * blend;
        g = g * (1.0 - blend) + fg * blend;
        b = b * (1.0 - blend) + fb * blend;
    }

    (r, g, b)
}

#[inline]
fn blend_rgb(base: (f32, f32, f32), top: (f32, f32, f32), alpha: f32) -> (f32, f32, f32) {
    (
        base.0 * (1.0 - alpha) + top.0 * alpha,
        base.1 * (1.0 - alpha) + top.1 * alpha,
        base.2 * (1.0 - alpha) + top.2 * alpha,
    )
}

fn sample_hypsometric(e: f32) -> (f32, f32, f32) {
    const STOPS: [(f32, [f32; 3]); 6] = [
        (0.00, [92.0, 152.0, 84.0]),
        (0.08, [158.0, 184.0, 108.0]),
        (0.20, [218.0, 198.0, 132.0]),
        (0.40, [172.0, 126.0, 88.0]),
        (0.64, [144.0, 136.0, 132.0]),
        (0.88, [246.0, 248.0, 252.0]),
    ];
    for i in 0..(STOPS.len() - 1) {
        if e >= STOPS[i].0 && e <= STOPS[i + 1].0 {
            let f = (e - STOPS[i].0) / (STOPS[i + 1].0 - STOPS[i].0);
            return (
                STOPS[i].1[0] + (STOPS[i + 1].1[0] - STOPS[i].1[0]) * f,
                STOPS[i].1[1] + (STOPS[i + 1].1[1] - STOPS[i].1[1]) * f,
                STOPS[i].1[2] + (STOPS[i + 1].1[2] - STOPS[i].1[2]) * f,
            );
        }
    }
    (246.0, 248.0, 252.0)
}

fn sample_temperature_ramp(tc: f32) -> (f32, f32, f32) {
    let t = ((tc + 40.0) / 85.0).clamp(0.0, 1.0);
    const STOPS: [(f32, [f32; 3]); 6] = [
        (0.00, [216.0, 236.0, 255.0]), // -40°C
        (0.24, [56.0, 136.0, 232.0]),  // -20°C
        (0.47, [48.0, 196.0, 152.0]),  // 0°C
        (0.65, [238.0, 212.0, 74.0]),  // +15°C
        (0.82, [238.0, 108.0, 42.0]),  // +30°C
        (1.00, [156.0, 22.0, 38.0]),   // +45°C
    ];
    for i in 0..(STOPS.len() - 1) {
        if t >= STOPS[i].0 && t <= STOPS[i + 1].0 {
            let f = (t - STOPS[i].0) / (STOPS[i + 1].0 - STOPS[i].0);
            return (
                STOPS[i].1[0] + (STOPS[i + 1].1[0] - STOPS[i].1[0]) * f,
                STOPS[i].1[1] + (STOPS[i + 1].1[1] - STOPS[i].1[1]) * f,
                STOPS[i].1[2] + (STOPS[i + 1].1[2] - STOPS[i].1[2]) * f,
            );
        }
    }
    (156.0, 22.0, 38.0)
}

fn sample_rain_ramp(m: f32) -> (f32, f32, f32) {
    const STOPS: [(f32, [f32; 3]); 5] = [
        (0.00, [214.0, 156.0, 88.0]),
        (0.25, [224.0, 208.0, 124.0]),
        (0.50, [106.0, 192.0, 122.0]),
        (0.75, [38.0, 148.0, 198.0]),
        (1.00, [76.0, 58.0, 186.0]),
    ];
    for i in 0..(STOPS.len() - 1) {
        if m >= STOPS[i].0 && m <= STOPS[i + 1].0 {
            let f = (m - STOPS[i].0) / (STOPS[i + 1].0 - STOPS[i].0);
            return (
                STOPS[i].1[0] + (STOPS[i + 1].1[0] - STOPS[i].1[0]) * f,
                STOPS[i].1[1] + (STOPS[i + 1].1[1] - STOPS[i].1[1]) * f,
                STOPS[i].1[2] + (STOPS[i + 1].1[2] - STOPS[i].1[2]) * f,
            );
        }
    }
    (76.0, 58.0, 186.0)
}

fn discrete_biome_color(id: u8) -> [u8; 3] {
    match id {
        0 => [8, 22, 54],
        1 => [14, 42, 84],
        2 => [24, 68, 120],
        3 => [48, 118, 162],
        4 => [54, 198, 196],
        5 => [226, 240, 248],
        6 | 7 => [38, 118, 172],
        8 => [222, 206, 162],
        9 => [96, 164, 84],
        10 => [138, 176, 94],
        11 => [68, 134, 66],
        12 => [42, 108, 68],
        13 => [174, 172, 112],
        14 => [192, 172, 136],
        15 => [226, 188, 126],
        16 => [176, 174, 88],
        17 => [68, 138, 56],
        18 => [32, 98, 44],
        19 => [54, 96, 74],
        20 => [156, 164, 140],
        21 => [138, 134, 108],
        22 => [152, 112, 88],
        23 => [124, 118, 114],
        24 => [94, 86, 86],
        25 => [244, 248, 252],
        26 => [236, 88, 26],
        27 => [212, 178, 92],
        28 => [86, 78, 74],
        29 => [62, 78, 74],
        30 => [28, 164, 128],
        31 => [168, 212, 240],
        32 => [78, 64, 98],
        33 => [64, 50, 52],
        34 => [242, 92, 32],
        35 => [196, 232, 250],
        36 => [216, 194, 98],
        37 => [108, 188, 128],
        _ => [128, 128, 128],
    }
}
