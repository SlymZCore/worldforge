use crate::beach::{self, Beach, Shore};
use crate::satellite;
use crate::mantle::{self, Lie, Mantle, Patches};
use crate::micro::{self, Bed, Micro, Place};
use crate::geology::{band_fade, crests, fine_band, sculpt, uplift, Sculpted, Site, Terrane};
use crate::volcanoes::{Volcanic, VolcanoKind};
use crate::flora::{self, Cover};
use crate::woods::{Land, Window, RELIEF_SEEN_M};
use crate::light::{self, Heights};
use crate::section::Under;
use crate::strata::{weathered, bend_m, crumple_m, suite_of, Exposure};
use crate::terrain::{CREST_LEVEL, face_of_fine, fine_pixel_dir, pixel_dir, Eroded, Field, Ground, Key, Terrain, FIRST_LEVEL, LAST_LEVEL};
use crate::palette::{
    basin_color, biome_color, cell_color, current_color, lerp_rgb, muted_land_color, pressure_color, scale_rgb,
    river_order_color, sst_color, wind_speed_color, RenderLayer, ALLUVIAL_COLOR, DELTA_COLOR,
    DELTA_MAP_COLOR, GLACIAL_COLOR, PLAIN_SEA_COLOR, SALT_COLOR, SEA_ICE_COLOR,
    moisture_color, temperature_color, cryosphere_color, koppen_color, reef_color, sea_ice_color, soil_color,
    vegetation_color, rock_map_color,
};
use rayon::prelude::*;
use std::sync::Mutex;
use world_core::hand::by_hand;
use world_core::math::{lerp, smoothstep, Vec3};
use world_core::noise::Noise3D;
use world_core::state::precipitation_mm;
use world_core::surface::{reef_light, sea_biome, Site as SurfaceSite};
use world_core::rock::SUITES;
use world_core::{Biome, Rock, Soil, Suite, Surface, Touch, WorldSeed, YearCycle};
use world_sim::mouths::{bites_m, cove_m, crag, gulf_m, held_share, octaves, rolling, shore_slope, BITES, COVES, GULFS};
use world_sim::refine::BROAD_RAD;
use world_sim::lakes::{LakeSample, ICE_SHEET_C};
use world_sim::ocean::sea_ice_cover;
use world_sim::rivers::{ruggedness, Rills, RiverSample, Walls, CELL_ORDER, RILL_PIXEL};
use world_sim::WorldSnapshot;

/// Texture resolution per quadtree tile (256x256 pixels for crisp 1:1 screen density).
pub const TILE_TEX_RES: usize = 256;
#[path = "kernel.rs"]
pub mod kernel;
#[cfg(not(feature = "kernel"))]
#[path = "gpu.rs"]
pub mod gpu;
/// Heights sent per side of a tile: every other pixel. The browser draws half of them on tiles seen from afar.
pub const TILE_MESH_RES: usize = 129;
/// Texture of the towers of karst in `static/materials.js`, after those of the rocks.
const KARST_KIND: u8 = 50;
// Deeper kinds never show on the ground; 48 & 49 are grass & soil there.
const _: () = assert!(Rock::Peridotite as u8 == 47 && Rock::Sand as u8 == 44);
/// Bytes per pixel that tell where water is: share of fresh water & its depth, distance to the sea, sand.
pub const SHORE_BYTES: usize = 4;
/// Distance to the sea that these bytes can hold (m).
const SHORE_REACH_M: f32 = 300.0;
/// Rocks are drawn half as fine: the browser adds their grain.
pub const ROCK_TEX_RES: usize = TILE_TEX_RES / 2;

/// Height of 8000 m in the tiles, before the scale of the relief; `app.js` & `geology.js` know it.
const DISPLAY_8KM: f32 = 0.034;

/// River water.
pub(crate) const RIVER_COLOR: [u8; 3] = [46, 104, 150];

/// Bathymetric ramp: coral shoals, turquoise shelf, continental slope, abyssal plains. Trenches
/// turn violet rather than black, so that their walls stay visible.
pub(crate) fn sea_floor_color(elev_m: f32) -> [u8; 3] {
    let d = -elev_m;
    if d < 115.0 {
        lerp_rgb([104, 214, 214], [62, 172, 198], d / 115.0)
    } else if d < 530.0 {
        lerp_rgb([62, 172, 198], [34, 118, 170], (d - 115.0) / 415.0)
    } else if d < 2300.0 {
        lerp_rgb([34, 118, 170], [19, 72, 130], (d - 530.0) / 1770.0)
    } else if d < 5300.0 {
        lerp_rgb([19, 72, 130], [14, 44, 96], (d - 2300.0) / 3000.0)
    } else {
        lerp_rgb([14, 44, 96], [50, 24, 92], (d - 5300.0) / 4700.0)
    }
}

/// Deep freshwater lakes, and pale salt or frozen ones.
const LAKE_COLOR: [u8; 3] = [28, 74, 112];
/// Their shallows
const LAKE_SHORE_COLOR: [u8; 3] = [74, 132, 146];
pub(crate) const SALT_LAKE_COLOR: [u8; 3] = [148, 186, 214];

/// High-precision f64 cube-sphere mapping for jitter-free LoD 15..17 ground-level tiles.
#[inline]
pub fn cube_to_sphere_f64(face: u8, u: f64, v: f64) -> Vec3 {
    let (x, y, z) = match face {
        0 => (1.0, v, -u),
        1 => (-1.0, v, u),
        2 => (u, 1.0, -v),
        3 => (u, -1.0, v),
        4 => (u, v, 1.0),
        _ => (-u, v, -1.0),
    };
    let inv = 1.0 / (x * x + y * y + z * z).sqrt();
    Vec3::new((x * inv) as f32, (y * inv) as f32, (z * inv) as f32)
}

/// Maps cube-sphere `(face, u, v)` with `u, v in [-1, 1]` to a unit sphere direction.
/// Identical math is used in `static/app.js` for exact tile alignment.
#[inline]
pub fn cube_to_sphere(face: u8, u: f32, v: f32) -> Vec3 {
    let raw = match face {
        0 => Vec3::new(1.0, v, -u),  // +X
        1 => Vec3::new(-1.0, v, u),  // -X
        2 => Vec3::new(u, 1.0, -v),  // +Y (North)
        3 => Vec3::new(u, -1.0, v),  // -Y (South)
        4 => Vec3::new(u, v, 1.0),   // +Z
        _ => Vec3::new(-u, v, -1.0), // -Z
    };
    raw.normalize()
}

/// Continuously sampled planetary properties at an arbitrary point on the unit sphere,
/// enriched with deterministic multi-scale micro-relief, carved valleys, and alpine streams.
/// What waves can do to the shore at one point, see [`cut_cliffs`].
#[derive(Clone, Copy, Default)]
pub(crate) struct Coast {
    /// Height above the sea before erosion, which grows steadily from the shoreline (m).
    above_m: f32,
    /// How likely the land is to end in a cliff, in `[0, 1]`, and how high (m).
    bold: f32,
    top_m: f32,
    /// Width of the beach (m), share of shingle in it & how free it is of rivers, both in `[0, 1]`.
    beach_m: f32,
    shingle: f32,
    quiet: f32,
    /// Shares of coral or limestone, and of lava, in the sand.
    pub lime: f32,
    pub lava: f32,
    /// Usual slope of the ground where it meets the sea there.
    grade: f32,
    /// How ragged & rocky the shoreline is, in `[0, 1]`.
    pub crag: f32,
    /// Distance to the shoreline (m), negative at sea. Only right near it: [`FAR_FROM_SHORE_M`] elsewhere.
    pub away_m: f32,
    /// Share of the strip that waves wash & spray, bare of any plant, in `[0, 1]`.
    pub strand: f32,
    /// How sandy or muddy that shore is rather than rocky, in `[0, 1]`.
    pub sand: f32,
    pub mud: f32,
}

/// Distance given to points that no shore is near.
const FAR_FROM_SHORE_M: f32 = 1.0e5;

#[derive(Clone, Copy, Default)]
pub(crate) struct SampledPoint {
    pub elev_m: f32,
    pub temp_c: f32,
    pub season_temp_c: f32, // displayed season, for sea ice; the rest follows annual means
    pub moisture: f32,
    pub wind_speed_ms: f32,
    pub pressure_hpa: f32,
    pub nearest_cell: usize,
    pub river: f32,     // 0..1 river water coverage of the pixel
    pub water_kind: u8, // 0 = dry/ocean, 2 = deep inland lake, 3 = pale/alkaline/icy lake
    pub riparian: f32,  // 0..1 lush valley/riverbank humidity boost
    pub alpine: f32,    // 0..1 membership of a high mountain chain
    pub plain: f32,     // 0..1 flat floodplain of river sediment
    pub delta: f32,     // 0..1 land built by a delta
    pub salt: f32,      // 0..1 salt crust
    pub glacial: f32,   // 0..1 valleys reshaped by glaciers
    pub order: f32,     // Strahler order of the river line, for the hydrology map
    pub line: f32,      // 0..1 coverage of that line
    pub gravel: f32,    // 0..1 bars of a braided river
    pub flood: f32,     // 0..1 flat ground along rivers
    pub lake_depth: f32, // 0..1 from the waterline to open water
    pub salty: bool,    // lake without an outlet
    pub fresh: f32,     // 0..1 share of river water in the water here: 1 inland, less & less past the mouth
    pub season_moisture: f32,
    pub river_size: f32, // see `RiverSample::size`
    pub log_flow: f32,  // log2 of the pixels of catchment, from the simulated erosion
    pub volcano: Volcanic,
    pub form: Sculpted,
    pub rock: Exposure,
    pub coast: Coast,
    pub beach: Beach,
    pub sea: f32,       // 0..1 share of sea around
    pub micro: Micro,
    pub bed: Bed,
    /// All that was changed by hand here
    pub hand: Touch,
}

/// Low-frequency planetary & noise fields evaluated on a seam-free coarse sub-grid
/// (20x20 for LoD >= 3, 54x54 for LoD 0..2) and bilinearly interpolated per pixel.
#[derive(Clone, Copy, Default)]
struct CoarseNode {
    base_elev: f32,
    /// Largest drop to a neighboring cell: how far noise may push the shoreline.
    local_drop: f32,
    stress: f32,
    orog_m: f32,
    wind_speed_ms: f32,
    pressure_hpa: f32,
    temp_c: f32,
    season_temp_c: f32,
    moisture: f32,
    glacial: f32,
    clim_jitter: f32,
    r_warp: Vec3,
    sea_warp: Vec3,
    meso_low: f32,
    sea_ridge: f32,
    seamount_n: f32,
    canyon_v: f32,
    belt_km: f32,
    young: f32,
    province: f32,
    /// Share of sea around, from the simulation.
    sea: f32,
    /// Mud of rivers in that sea (mg/l), times its share.
    mud: f32,
    season_moisture: f32,
    /// Share of each pile of rocks, how crumpled they are & the altitude of their reference level.
    shares: [f32; SUITES],
    folding: f32,
    top_m: f32,
}

impl CoarseNode {
    #[inline(always)]
    fn add_scaled(&mut self, n: &Self, w: f32) {
        self.base_elev += n.base_elev * w;
        self.local_drop += n.local_drop * w;
        self.stress += n.stress * w;
        self.orog_m += n.orog_m * w;
        self.wind_speed_ms += n.wind_speed_ms * w;
        self.pressure_hpa += n.pressure_hpa * w;
        self.temp_c += n.temp_c * w;
        self.season_temp_c += n.season_temp_c * w;
        self.moisture += n.moisture * w;
        self.glacial += n.glacial * w;
        self.clim_jitter += n.clim_jitter * w;
        self.r_warp = self.r_warp + n.r_warp * w;
        self.sea_warp = self.sea_warp + n.sea_warp * w;
        self.meso_low += n.meso_low * w;
        self.sea_ridge += n.sea_ridge * w;
        self.seamount_n += n.seamount_n * w;
        self.canyon_v += n.canyon_v * w;
        self.belt_km += n.belt_km * w;
        self.young += n.young * w;
        self.province += n.province * w;
        self.sea += n.sea * w;
        self.mud += n.mud * w;
        self.season_moisture += n.season_moisture * w;
        for (s, o) in self.shares.iter_mut().zip(&n.shares) {
            *s += o * w;
        }
        self.folding += n.folding * w;
        self.top_m += n.top_m * w;
    }
}

#[derive(Clone, Copy)]
struct CoarseFlags {
    nyquist_freq: f32,
    meso_split: u32,
    sea_ridge_coarse: bool,
    seamount_coarse: bool,
    canyon_v_coarse: bool,
    pixel_rad: f32,
    /// Whether rills are drawn
    rills: bool,
    /// Highest noise frequency that the coarse grid can hold.
    coarse_freq: f32,
}

impl CoarseFlags {
    fn for_tile(level: u8, coarse_step_rad: f32, pixel_step_rad: f32) -> Self {
        let max_coarse_freq = 0.24 / coarse_step_rad.max(1e-9);
        let nyquist_freq = 0.85 / pixel_step_rad.max(1e-9);
        let meso_oct = 6u32;

        // Count how many leading octaves of `meso` (f0 = 15.0, lac = 2.12) fit below max_coarse_freq
        let mut meso_split = 0u32;
        let mut f = 15.0f32;
        while meso_split < meso_oct && f <= max_coarse_freq {
            meso_split += 1;
            f *= 2.12;
        }

        let sea_ridge_max_f = 20.0 * 2.16f32.powi(5);
        let seamount_max_f = 36.0 * 2.15f32.powi(4);
        let canyon_v_max_f = 32.0 * 2.18f32.powi(4);

        let _ = level;
        Self {
            nyquist_freq,
            meso_split,
            sea_ridge_coarse: sea_ridge_max_f.min(nyquist_freq) <= max_coarse_freq,
            seamount_coarse: seamount_max_f.min(nyquist_freq) <= max_coarse_freq,
            canyon_v_coarse: canyon_v_max_f.min(nyquist_freq) <= max_coarse_freq,
            pixel_rad: pixel_step_rad,
            rills: pixel_step_rad < RILL_PIXEL,
            coarse_freq: (0.35 / coarse_step_rad.max(1e-9)).min(nyquist_freq),
        }
    }
}

/// Blends three coarse nodes with quadratic B-spline weights: first the rows around a line of
/// pixels, then the columns around each pixel. Unlike bilinear interpolation its slope is
/// continuous, so hillshading shows no square facets.
#[inline]
fn blend_nodes(nodes: [&CoarseNode; 3], weights: [f32; 3]) -> CoarseNode {
    let mut out = CoarseNode::default();
    for (n, w) in nodes.into_iter().zip(weights) {
        out.add_scaled(n, w);
    }
    out
}

/// Slowly varying fields on a sparse grid covering a square of pixels. Its nodes lie on multiples
/// of `stride` pixels of the face, so that neighboring squares share them bit for bit.
struct CoarseGrid {
    stride: i32,
    /// First node, in strides.
    x0: i32,
    y0: i32,
    res: usize,
    nodes: Vec<CoarseNode>,
    /// Nearest cell of each node
    near: Vec<u32>,
    flags: CoarseFlags,
}

impl CoarseGrid {
    /// Stride, first node, nodes per side & flags of the grid of a square.
    fn frame(cell_rad: f32, level: u8, x0: i32, y0: i32, side: usize) -> (i32, i32, i32, usize, CoarseFlags) {
        let pixel_rad = 2.0 / (1u32 << level) as f32 * 0.7854 / (TILE_TEX_RES - 1) as f32;
        let stride: i32 = if level <= 2 { 5 } else { 15 };
        // Fine cells need nodes at most half a cell apart.
        let stride = if cell_rad < BROAD_RAD { stride.min((0.52 * cell_rad / pixel_rad) as i32).max(1) } else { stride };
        let flags = CoarseFlags::for_tile(level, pixel_rad * stride as f32, pixel_rad);
        // Squares are read at even pixels, from one before the first to two after the last.
        let more = i32::from(stride == 1);
        let first = |p: i32| p.div_euclid(stride) - 1 - more;
        (stride, first(x0), first(y0), (side as i32 / stride + 5 + more) as usize, flags)
    }

    #[allow(clippy::too_many_arguments)]
    fn new(world: &WorldSnapshot, noises: &Noises, face: u8, level: u8, x0: i32, y0: i32, side: usize) -> Self {
        let (stride, gx0, gy0, res, flags) = Self::frame(world.mesh.avg_edge_rad, level, x0, y0, side);
        let mut nodes = vec![CoarseNode::default(); res * res];
        let mut near = vec![0u32; res * res];
        nodes.par_chunks_exact_mut(res).zip(near.par_chunks_exact_mut(res)).enumerate().for_each(|(j, (row, near))| {
            let y = (gy0 + j as i32) * stride;
            let mut hint = world.mesh.nearest_cell(pixel_dir(face, level, gx0 * stride, y));
            for (i, (out, near)) in row.iter_mut().zip(near).enumerate() {
                let dir = pixel_dir(face, level, (gx0 + i as i32) * stride, y);
                (*out, hint) =
                    evaluate_coarse_node(world, dir, hint, level, &flags, &noises.macro_, &noises.ridge, &noises.valley);
                *near = hint as u32;
            }
        });
        Self { stride, x0: gx0, y0: gy0, res, nodes, near, flags }
    }

    /// Nearest node to a pixel (relative to `first`), and the weights around it.
    #[inline]
    fn around(&self, p: i32, first: i32) -> (usize, [f32; 3]) {
        let rel = p - first * self.stride;
        let near = (rel + self.stride / 2) / self.stride;
        (near as usize, bspline_weights(rel as f32 / self.stride as f32 - near as f32))
    }

    /// As `node` on `line`, at one pixel, and a cell close to it.
    #[inline]
    fn at(&self, x: i32, y: i32) -> (CoarseNode, usize) {
        let ((cx, wx), (cy, wy)) = (self.around(x, self.x0), self.around(y, self.y0));
        let n = |i: usize, j: usize| &self.nodes[(cy + j - 1) * self.res + cx + i - 1];
        let column = |i: usize| blend_nodes([n(i, 0), n(i, 1), n(i, 2)], wy);
        (blend_nodes([&column(0), &column(1), &column(2)], wx), self.near[cy * self.res + cx] as usize)
    }

    /// Nodes blended for the pixels of line `y`.
    fn line(&self, y: i32) -> Vec<CoarseNode> {
        let (cy, wy) = self.around(y, self.y0);
        let row = |r: usize| &self.nodes[r * self.res..(r + 1) * self.res];
        let (a, b, c) = (row(cy - 1), row(cy), row(cy + 1));
        (0..self.res).map(|x| blend_nodes([&a[x], &b[x], &c[x]], wy)).collect()
    }

    #[inline]
    fn node(&self, line: &[CoarseNode], x: i32) -> CoarseNode {
        let (cx, wx) = self.around(x, self.x0);
        blend_nodes([&line[cx - 1], &line[cx], &line[cx + 1]], wx)
    }
}

/// Sample grids of finished tiles, kept for the next ones: they weigh several MB, which the
/// system would otherwise hand out page by page for every tile.
static SAMPLE_GRIDS: Mutex<Vec<Vec<SampledPoint>>> = Mutex::new(Vec::new());
const MAX_SAMPLE_GRIDS: usize = 8;

/// Quadratic B-spline weights for `t` in `[-0.5, 0.5]` around the nearest node.
#[inline]
fn bspline_weights(t: f32) -> [f32; 3] {
    [0.5 * (0.5 - t) * (0.5 - t), 0.75 - t * t, 0.5 * (0.5 + t) * (0.5 + t)]
}

/// `dir` displaced by up to about half a cell, so that limits known at the scale of a cell wind
/// like natural ones.
#[inline]
fn wander(world: &WorldSnapshot, noise: &Noise3D, dir: Vec3, nyquist: f32) -> Vec3 {
    let freq = 22.0 * (BROAD_RAD / world.mesh.avg_edge_rad).max(1.0);
    let shift = |o: Vec3| noise.fbm_band(dir + o, 6, freq, 2.15, 0.62, nyquist);
    let shift = Vec3::new(
        shift(Vec3::new(4.1, 8.3, 2.7)),
        shift(Vec3::new(9.2, 1.5, 6.4)),
        shift(Vec3::new(2.8, 5.9, 11.1)),
    );
    (dir + shift * (2.4 * world.mesh.avg_edge_rad)).normalize()
}

#[inline]
fn evaluate_coarse_node(
    world: &WorldSnapshot,
    dir: Vec3,
    hint: usize,
    level: u8,
    flags: &CoarseFlags,
    n_macro: &Noise3D,
    n_ridge: &Noise3D,
    n_valley: &Noise3D,
) -> (CoarseNode, usize) {
    let nearest = world.mesh.nearest_cell_from(dir, hint);
    let weights = world.mesh.smooth_weights(dir, nearest);

    let base_elev = world.rivers.coast.regional_altitude(&world.mesh, dir, &weights);
    let mut local_drop = 0.0f32;
    let mut stress = 0.0f32;
    let mut orog_m = 0.0f32;
    let mut wind_speed_ms = 0.0f32;
    let mut pressure_hpa = 0.0f32;
    let mut belt_km = 0.0f32;
    let mut young = 0.0f32;
    let mut sea = 0.0f32;
    let mut mud = 0.0f32;
    for &(ci, wt) in &weights {
        belt_km += world.tectonics.belt_dist_km[ci].min(3000.0) * wt;
        young += (world.tectonics.orogeny_lift_m[ci] / 1800.0).min(1.0) * wt;
        let h = &world.elevation.elevation_m;
        if h[ci] <= 0.0 {
            sea += wt;
            mud += world.surface.sediment_mg_l[ci] * wt;
        }
        local_drop += world.rivers.coast.drop_m(ci) * wt;
        stress += world.tectonics.boundary_stress[ci] * wt;
        orog_m += (world.tectonics.orogeny_lift_m[ci] + world.tectonics.paleo_relief_m[ci] * 0.72) * wt;
        wind_speed_ms += world.atmo_ocean.wind_speed_ms[ci] * wt;
        pressure_hpa += world.atmo_ocean.pressure_hpa[ci] * wt;
    }

    // Climates mix along winding limits, at every scale the grid can hold.
    let clim_dir = wander(world, n_macro, dir, flags.coarse_freq);
    let clim_cell = world.mesh.nearest_cell_from(clim_dir, nearest);
    let clim_weights = world.mesh.smooth_weights(clim_dir, clim_cell);

    // Annual means: vegetation, permanent ice & rivers must not follow the displayed season.
    let mut temp_c = 0.0f32;
    let mut season_temp_c = 0.0f32;
    let mut moisture = 0.0f32;
    let mut season_moisture = 0.0f32;
    let mut glacial = 0.0f32;
    for &(ci, wt) in &clim_weights {
        glacial += world.traces.glacial[ci] * wt;
        temp_c += world.annual_climate.temperature_c[ci] * wt;
        season_temp_c += world.climate.temperature_c[ci] * wt;
        moisture += world.annual_climate.moisture[ci] * wt;
        season_moisture += world.climate.moisture[ci] * wt;
    }

    let clim_jitter = n_macro.fbm_band(
        dir + Vec3::new(13.7, 2.9, 7.1),
        4,
        28.0,
        2.1,
        0.5,
        flags.nyquist_freq,
    );

    // Limits between rocks wind too, but not along those of climates.
    let rock_dir = wander(world, n_valley, dir, flags.coarse_freq);
    let rock_cell = world.mesh.nearest_cell_from(rock_dir, nearest);
    let shares = world_sim::geology::shares(&world.geology, &world.mesh.smooth_weights(rock_dir, rock_cell));
    let folding: f32 = Suite::ALL.iter().map(|&s| shares[s as usize] * s.folding()).sum();
    // Rock that is gone bares deeper beds.
    let worn_m: f32 = weights.iter().map(|&(i, w)| (world.raw_elevation.elevation_m[i] - world.elevation.elevation_m[i]) * w).sum();
    // Basins sink as they fill: little of their beds is gone.
    let worn_m = worn_m * lerp(0.25, 1.0, folding);
    let top_m = base_elev.max(-400.0) + worn_m + bend_m(n_ridge, dir, folding, belt_km, clim_jitter, flags.coarse_freq);

    let _ = level;
    let meso_oct = 6u32;
    let meso_low = if flags.meso_split > 0 && world.rivers.coast.held <= 0.0 {
        n_macro.fbm_split(
            dir,
            meso_oct,
            0,
            flags.meso_split,
            15.0,
            2.12,
            0.54,
            flags.nyquist_freq,
        )
    } else {
        0.0
    };

    let mut node = CoarseNode {
        base_elev,
        local_drop,
        stress,
        orog_m,
        wind_speed_ms,
        pressure_hpa,
        temp_c,
        season_temp_c,
        moisture,
        glacial,
        clim_jitter,
        meso_low,
        belt_km,
        young,
        sea,
        mud,
        season_moisture,
        shares,
        folding,
        top_m,
        province: n_macro.fbm(dir + Vec3::new(17.3, 5.8, 3.9), 3, 7.0, 2.1, 0.5),
        ..CoarseNode::default()
    };

    // Fjords bring the sea into high coasts.
    let might_be_ocean = base_elev < 1900.0;
    let might_be_land = base_elev > -1400.0;

    if might_be_ocean {
        node.sea_warp = Vec3::new(
            n_macro.fbm_band(dir + Vec3::new(6.7, 2.4, 9.1), 3, 14.0, 2.05, 0.52, flags.nyquist_freq),
            n_macro.fbm_band(dir + Vec3::new(2.1, 7.9, 4.3), 3, 14.0, 2.05, 0.52, flags.nyquist_freq),
            n_macro.fbm_band(dir + Vec3::new(8.5, 4.1, 1.8), 3, 14.0, 2.05, 0.52, flags.nyquist_freq),
        );
        let sea_dir = (dir + node.sea_warp * 0.028).normalize();
        if flags.sea_ridge_coarse {
            node.sea_ridge = n_ridge.ridged_band(sea_dir, 6, 20.0, 2.16, 0.55, flags.nyquist_freq);
        }
        if flags.seamount_coarse {
            node.seamount_n = n_valley.ridged_band(
                sea_dir + Vec3::new(4.2, 8.1, 1.7),
                5,
                36.0,
                2.15,
                0.54,
                flags.nyquist_freq,
            );
        }
        if flags.canyon_v_coarse {
            node.canyon_v = n_valley.ridged_band(sea_dir, 5, 32.0, 2.18, 0.54, flags.nyquist_freq);
        }
    }

    if might_be_land {
        node.r_warp = Vec3::new(
            n_macro.fbm_band(dir + Vec3::new(5.3, 1.1, 7.8), 3, 10.5, 2.0, 0.5, flags.nyquist_freq),
            n_macro.fbm_band(dir + Vec3::new(1.9, 8.4, 3.2), 3, 10.5, 2.0, 0.5, flags.nyquist_freq),
            n_macro.fbm_band(dir + Vec3::new(7.1, 3.6, 9.5), 3, 10.5, 2.0, 0.5, flags.nyquist_freq),
        );
    }

    (node, nearest)
}

/// Noise fields of a world.
struct Noises {
    macro_: Noise3D,
    ridge: Noise3D,
    valley: Noise3D,
    micro: Noise3D,
}

impl Noises {
    fn new(world: &WorldSnapshot) -> Self {
        let seed = WorldSeed::from_str(&world.params.seed);
        let noise = |name: &str| Noise3D::new(seed.stage_u64(name));
        Self {
            macro_: noise("lod_macro"),
            ridge: noise("lod_ridge"),
            valley: noise("lod_valley"),
            micro: noise("lod_micro"),
        }
    }
}

/// Ground of one point before mountains & landforms: coasts, river valleys, lakes, volcanoes.
struct Foundation {
    elev_m: f32,
    /// The same before rivers dig it, which tells how far the sea is: down in their valleys, the ground is low
    /// but no shore is near.
    coast_m: f32,
    volcano: Volcanic,
    river: RiverSample,
    lake: Option<LakeSample>,
    /// > 0 on headlands, < 0 in bays, see [`Shore`].
    jut: f32,
    /// How ragged the shore is & how steep it usually is there.
    crag: f32,
    grade: f32,
    /// Share of the ground that rivers or volcanoes raised out of the sea.
    made: f32,
}

/// Deepest cut of a rill (m).
const RILL_CUT_M: f32 = 6.0;
/// Level of the ground on which rills are traced (~77 m per pixel).
const RILL_GROUND: u8 = 9;

/// Altitude of the ground at a level without rills.
fn ground_before_rills(world: &WorldSnapshot, terrain: &Terrain, noises: &Noises, dir: Vec3) -> f32 {
    let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| ground_square(world, terrain, noises, face, level, x0, y0, side);
    let radius_m = world.params.planet.radius_km * 1000.0;
    rill_ground(world, terrain, noises, dir, |face, x, y| terrain.sample(face, RILL_GROUND, x, y, 1, radius_m, &ground)[0])
}

/// Pixel of the ground of rills that holds a point.
fn rill_pixel(dir: Vec3) -> (u8, i32, i32) {
    let (face, u, v) = crate::terrain::face_of(dir);
    let size = f64::from((1i32 << RILL_GROUND) * (TILE_TEX_RES as i32 - 1));
    (face, ((u + 1.0) * 0.5 * size).round() as i32, ((v + 1.0) * 0.5 * size).round() as i32)
}

/// Finest wave of the bends of rivers where rills are traced.
const RILL_NYQUIST: f32 = 0.85 / (2.0 * RILL_PIXEL);

/// As `ground_before_rills`, whatever gives the eroded relief.
#[inline]
fn rill_ground(world: &WorldSnapshot, terrain: &Terrain, noises: &Noises, dir: Vec3, eroded: impl FnOnce(u8, i32, i32) -> Eroded) -> f32 {
    let (face, x, y) = rill_pixel(dir);
    let size = f64::from((1i32 << RILL_GROUND) * (TILE_TEX_RES as i32 - 1));
    let pixel = 2.0 / size as f32 * 0.7854;
    let flags = CoarseFlags::for_tile(RILL_GROUND, pixel * 15.0, pixel);
    let d = pixel_dir(face, RILL_GROUND, x, y);
    let near = world.mesh.nearest_cell(d);
    let (c, near) =
        evaluate_coarse_node(world, d, near, RILL_GROUND, &flags, &noises.macro_, &noises.ridge, &noises.valley);
    let eroded = eroded(face, x, y);
    let fine = fine_pixel_dir(face, RILL_GROUND, x, y);
    evaluate_point_fast(world, terrain, d, &c, near, RILL_GROUND, &flags, noises, eroded, 0.0, fine, false).elev_m
}

fn trace_rills(world: &WorldSnapshot, terrain: &Terrain, noises: &Noises, cell: u32, spring: u16) -> Rills {
    world.rivers.grow_rills(&world.mesh, cell as usize, spring as usize, &|p| {
        ground_before_rills(world, terrain, noises, world.rivers.drawn_at(&noises.valley, p, 0.85 / (2.0 * RILL_PIXEL)))
    })
}

/// Traces all the rills of a square of pixels, each one once, before many threads ask for them.
fn prepare_rills(world: &WorldSnapshot, terrain: &Terrain, noises: &Noises, face: u8, level: u8, x0: i32, y0: i32, side: usize) {
    let mut found = rills_around(world, noises, face, level, x0, y0, side);
    found.retain(|&key| !terrain.knows_rills(key));
    found.par_iter().for_each(|&(cell, spring)| {
        terrain.rills(cell, spring, || trace_rills(world, terrain, noises, cell, spring));
    });
}

/// Rills that a square of pixels may show.
fn rills_around(world: &WorldSnapshot, noises: &Noises, face: u8, level: u8, x0: i32, y0: i32, side: usize) -> Vec<(u32, u16)> {
    let pixel_rad = 2.0 / ((1i64 << level) * (TILE_TEX_RES as i64 - 1)) as f32 * 0.7854;
    if pixel_rad >= RILL_PIXEL {
        return Vec::new();
    }
    // A point every ~400 m finds them all.
    let steps = ((side as f32 * pixel_rad / 6.0e-5).ceil() as usize).clamp(2, 64);
    let at = |p: i32, k: usize| p + (k * (side - 1) / steps) as i32;
    let mut found: Vec<(u32, u16)> = (0..=steps)
        .into_par_iter()
        .flat_map_iter(|j| {
            let mut out = Vec::new();
            let mut hint = world.mesh.nearest_cell(pixel_dir(face, level, x0, at(y0, j)));
            for i in 0..=steps {
                let dir = pixel_dir(face, level, at(x0, i), at(y0, j));
                hint = world.mesh.nearest_cell_from(dir, hint);
                world.rivers.springs_around(&world.mesh, &noises.valley, dir, hint, 0.85 / pixel_rad, &mut out);
            }
            out.sort_unstable();
            out.dedup();
            out
        })
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// How much a river fills the pools of sea water on its way, in `[0, 1]`: on its banks, far enough from its mouth.
#[inline]
fn filled(river: &RiverSample) -> f32 {
    (1.0 - smoothstep(0.15, 0.35, river.tidal)) * levee(river)
}

/// 1 along the water, 0 two half-widths away: floods drop their silt right beside the river.
#[inline]
fn levee(river: &RiverSample) -> f32 {
    // Far from any river, both distances are 0.
    if river.half_m <= 0.0 { 0.0 } else { smoothstep(-1.8 * river.half_m, -0.2 * river.half_m, river.wade_m) }
}

#[inline]
fn lay_foundation(
    world: &WorldSnapshot,
    terrain: &Terrain,
    dir: Vec3,
    fine_dir: [f64; 3],
    c: &CoarseNode,
    nearest_cell: usize,
    flags: &CoarseFlags,
    noises: &Noises,
    touch: &Touch,
) -> Foundation {
    let Noises { macro_: n_macro, valley: n_valley, micro: n_micro, .. } = noises;
    // As in `Coast::ground_m`: rivers must find the same ground.
    let base_elev = c.base_elev + touch.lift_m;
    let own = 1.0 - touch.smooth;

    let rough = world.params.tectonics.relief_roughness;
    let nyq = flags.nyquist_freq;

    // Rivers & landforms of the simulation at this point
    let mut river = if base_elev > -1400.0 {
        let rills = |cell: u32, spring: u16, f: &mut dyn FnMut(&Rills)| {
            terrain.with_rills(cell, spring, || trace_rills(world, terrain, noises, cell, spring), f)
        };
        let rills: Option<world_sim::rivers::RillSource> = if flags.rills { Some(&rills) } else { None };
        world.rivers.sample_fine(&world.mesh, n_valley, dir, fine_dir, nearest_cell, flags.pixel_rad, nyq, rills, touch.lift_m)
    } else {
        RiverSample::default()
    };
    // Smoothed by hand, the ground no longer climbs from one river to the next.
    river.walls.grip *= own;
    river.ravine.grip *= own;
    // Volcanoes turn all but large rivers away.
    let mut volcano = terrain.volcanoes.sample(n_macro, dir, nearest_cell, nyq);
    volcano.lift_m *= own;
    if volcano.lift_m > 0.0 {
        let large = (river.corridor / river.valley.max(1e-6)).min(1.0);
        let left = 1.0 - smoothstep(50.0, 260.0, volcano.lift_m) * (1.0 - large);
        river.walls.ceil_m += volcano.lift_m + 6000.0 * (1.0 - left);
        river.walls.floor_m -= 6000.0 * (1.0 - left);
        river.ravine.ceil_m += 6000.0 * (1.0 - left);
        river.ravine.floor_m -= 6000.0 * (1.0 - left);
        river.rill *= left;
        for v in [&mut river.water, &mut river.valley, &mut river.inside, &mut river.gorge, &mut river.channel, &mut river.floodplain, &mut river.firm, &mut river.banks, &mut river.oxbow, &mut river.line] {
            *v *= left;
        }
    }
    // 1. Multi-scale coastal gulfs, bays, spits & islets (crisp coastlines at all zoom levels)
    let meso_oct = 6u32;
    let held = world.rivers.coast.held;
    let meso = if held > 0.0 {
        // The cells hold the widest ones: few are left.
        octaves(GULFS, |f| (1.0 - held_share(f, held)) * band_fade(f, nyq), |f| n_macro.sample_sharp(fine_dir, f64::from(f)))
    } else { c.meso_low + if c.sea > 0.0 && base_elev.abs() < 900.0 {
        // Next to the sea, in double precision: the slope from a pixel to the next tells how far the shore is.
        let (mut sum, mut norm, mut freq, mut amp) = (0.0f32, 0.0f32, 15.0f32, 1.0f32);
        for k in 0..meso_oct {
            if k >= flags.meso_split && freq < nyq {
                sum += n_macro.sample_sharp(fine_dir, f64::from(freq)) * amp * ((nyq - freq) / (0.5 * nyq)).clamp(0.0, 1.0);
            }
            norm += amp;
            amp *= 0.54;
            freq *= 2.12;
        }
        sum / norm
    } else {
        n_macro.fbm_split(dir, meso_oct, flags.meso_split, meso_oct, 15.0, 2.12, 0.54, nyq)
    } };
    // `Coast::ground_m` follows the same steps to find where rivers meet the sea.
    let mut elev_m = base_elev + meso * gulf_m(base_elev, c.local_drop, rough) * own;

    // Fine shoreline coves, beaches, lagoons & offshore islets near sea level
    let (mut jut, mut ragged) = (0.0f32, 0.0f32);
    let slope = shore_slope(base_elev, elev_m, c.local_drop, rough, world.mesh.avg_edge_rad);
    if elev_m.abs() < 620.0 && 88.0 < nyq {
        // In double precision: once shifted, `dir` only moves by steps of 3 m, which would weave a grid.
        let at = [fine_dir[0] + 3.1, fine_dir[1] + 7.4, fine_dir[2] + 1.9];
        let (mut sum, mut norm, mut freq, mut amp) = (0.0f32, 0.0f32, 88.0f32, 1.0f32);
        for _ in 0..5 {
            if freq < nyq {
                sum += n_micro.sample_sharp(at, f64::from(freq)) * amp * ((nyq - freq) / (0.5 * nyq)).clamp(0.0, 1.0);
            }
            norm += amp;
            amp *= 0.53;
            freq *= 2.15;
        }
        jut = sum / norm;
        ragged = crag(n_micro, at, jut);
        let shore_detail = if held > 0.0 {
            octaves(COVES, |f| (1.0 - held_share(f, held)) * band_fade(f, nyq), |f| n_micro.sample_sharp(at, f64::from(f)))
        } else {
            jut
        };
        elev_m += shore_detail * cove_m(elev_m, base_elev, c.local_drop, rough) * own;
        elev_m += bites_m(n_micro, at, elev_m, slope, ragged, BITES, nyq) * own;
    }

    // Noise digs no pools of sea water behind the coast.
    let dry_m = world.rivers.coast.without_pools(dir, elev_m, base_elev, c.base_elev, c.sea);
    let filled_m = dry_m - elev_m;
    elev_m = dry_m;
    let pond = world.rivers.coast.ponds.sample(dir, dry_m, touch.lake);

    let sunk_m = (-elev_m).max(0.0);
    if river.built > 0.0 {
        // Sediment fills the shallows in front of deltas up to a few meters above the sea.
        let silt = 3.0 + 3.0 * n_micro.fbm_band(dir, 4, 300.0, 2.1, 0.5, nyq);
        elev_m += (silt - elev_m).max(0.0) * river.built;
    }
    // Here is the coast: rivers cut through it but do not move it. The floor of the sea is not theirs to
    // raise, except for the pools on their way far enough from their mouth: their banks would be capes there.
    // Nor do the rims of hollows filled that way get beaches: they stand higher for all that looks for a shore.
    let mut coast_m = elev_m + if elev_m > 0.0 { 40.0 * smoothstep(0.0, 1.5, filled_m) } else { 0.0 };
    let ashore = if elev_m > 0.0 { 1.0 } else { filled(&river) * (1.0 - smoothstep(1.0, 5.0, sunk_m)) };

    // On plains, brooks run on the ground as it is.
    let brook = river.flat * (1.0 - river.firm);
    river.bed_m = lerp(river.bed_m, river.bed_m.min(elev_m.max(0.0) + 1.0), brook);
    river.valley_m = lerp(river.valley_m, river.valley_m.min(elev_m.max(0.0) + 1.0), brook);

    // Low shores stay low: there, brooks come down to the beach instead of holding it up, and valley sides do not
    // climb above the ground. The higher it is, the more they may: a limit would show as a cliff.
    if elev_m > 0.0 {
        // Steep coasts are not beaches: there the river has the last word, little by little from the edge of its valley.
        let over_m = (river.bed_m - elev_m).max(0.0);
        let steep_m = smoothstep(15.0, 60.0, over_m) * smoothstep(0.0, 0.6, river.inside) * (over_m + 300.0);
        let top = elev_m + 0.05 * elev_m * elev_m + steep_m;
        river.walls.floor_m = river.walls.floor_m.min(top - 0.8 * elev_m);
        river.walls.ceil_m = river.walls.ceil_m.max(river.walls.floor_m + 2.0);
        river.bed_m = lerp(river.bed_m.min(top), river.bed_m, river.firm);
    }

    // 2. River valleys follow the real river bed, always downhill to the sea.
    if river.valley > 0.0 {
        let to_bed = (river.valley_m - elev_m).clamp(-river.dig_m, river.dig_m);
        // Raise hollows of the detail noise to the bed, but never bridge open water.
        let pull = if to_bed > 0.0 {
            // Next to the sea, only the banks.
            river.inland * ashore * (1.0 - smoothstep(0.0, 0.10, c.sea))
        } else {
            // Past the shore, valleys stop digging: the current spreads & drops its load.
            smoothstep(-30.0, 0.0, elev_m)
        };
        elev_m += to_bed * pull * river.valley;
    }
    // Flood plains & beds: the ground is exactly where the river needs it.
    // Nor do they build causeways across bays: near the sea, only the bed itself fills the pools on
    // its way, and nothing past the mouth.
    let bay = smoothstep(0.0, 0.10, c.sea) * (1.0 - smoothstep(-2.0, 0.0, elev_m));
    let raise = river.inland * ashore;
    let dig = smoothstep(-30.0, 0.0, elev_m);
    let hold = if river.bed_m > elev_m { raise } else { dig };
    // Between two rivers, the plain goes smoothly from the level of one to that of the other.
    let plain_m = lerp(river.valley_m, river.bed_m, smoothstep(-450.0, -60.0, river.wade_m));
    // Low ground only rises to natural levees: a whole plain lifted to their level would stand out as a strip.
    let to_plain = plain_m + 2.5 - elev_m;
    let beside = if to_plain > 0.0 { raise * (1.0 - bay) * levee(&river) } else { dig };
    elev_m += to_plain.clamp(-river.bite_m, river.bite_m) * river.floodplain * beside;
    elev_m += (river.bed_m - elev_m).clamp(-river.bite_m, river.bite_m) * river.channel * hold;
    // The sea floods the valleys of glaciers: their banks are its shores. Pools that rivers have filled have none.
    let flooded = smoothstep(-0.5, -6.0, river.bed_m) * (river.valley > 0.0) as u8 as f32;
    coast_m = if elev_m > 0.0 && coast_m <= 0.0 { elev_m.max(3.0) } else { lerp(coast_m, elev_m, flooded) };
    if elev_m <= 0.0 {
        coast_m = elev_m;
    }
    let mut lake = if base_elev > -1400.0 {
        world.lakes.sample(&world.mesh, n_macro, dir, nearest_cell, nyq)
    } else {
        None
    };
    if let Some(pond) = pond.filter(|p| lake.is_none_or(|l| p.shore > l.shore)) {
        lake = Some(pond);
    } else if let Some(lake) = &mut lake {
        // Winding shores must not reach over the valley of a river that flows higher up.
        let above = smoothstep(8.0, 40.0, river.bed_m - lake.level_m) * smoothstep(0.0, 0.4, river.corridor.max(river.firm));
        lake.shore *= 1.0 - above;
        lake.water &= above < 0.5;
    }
    if let Some(lake) = lake.as_mut().filter(|_| touch.lake < 0.0) {
        lake.shore *= 1.0 + touch.lake;
        lake.water &= touch.lake > -0.5;
    }
    if let Some(lake) = lake {
        // The detail noise must neither drown the shores in the sea nor bury the lake.
        elev_m += (lake.level_m - elev_m) * lake.shore;
        coast_m += (lake.level_m - coast_m) * lake.shore;
    }
    // Rivers & lakes keep their place at the foot of volcanoes.
    let room = (1.0 - lake.map_or(0.0, |l| l.shore)) * (1.0 - river.firm.max(river.delta));
    elev_m += volcano.lift_m * room;
    coast_m += volcano.lift_m * room;
    if let Some(reef) = volcano.reef {
        elev_m = elev_m.max(reef);
        coast_m = coast_m.max(reef);
    }
    // Without a river to carry debris away, nothing digs far below the ground: pits would open between the valleys.
    if river.afar > 0.0 && elev_m > 0.0 {
        let free_m = (300.0 + 0.80 * elev_m) * (1.0 - smoothstep(0.20, 1.0, river.afar));
        let least_m = elev_m - 40.0 - 0.06 * elev_m - free_m;
        river.walls.floor_m = river.walls.floor_m.max(least_m.min(river.walls.ceil_m - 2.0));
    }
    volcano.basin *= room;
    volcano.lake &= room > 0.9 && c.temp_c > -6.0 && c.moisture > 0.3;
    Foundation { elev_m, coast_m, volcano, river, lake, jut, crag: ragged, grade: slope / (world.params.planet.radius_km * 1000.0), made: smoothstep(0.0, 1.5, sunk_m) }
}

impl Foundation {
    fn site(&self, c: &CoarseNode, touch: &Touch) -> Site {
        let base_elev = c.base_elev + touch.lift_m;
        let alpine = touch.rugged(|made_m| ruggedness(c.orog_m, base_elev, c.local_drop.max(made_m)))
            * smoothstep(20.0, 600.0, self.elev_m.max(0.5 * base_elev))
            * (1.0 - 0.9 * self.volcano.buried);
        let river = &self.river;
        let held = self.volcano.basin.max(river.firm).max(river.delta).max(0.6 * river.gorge * smoothstep(0.0, 200.0, river.dig_m));
        Site {
            elev_m: self.elev_m,
            alpine,
            young: c.young,
            belt_km: c.belt_km,
            province: c.province,
            ground: {
                let mut ground = Terrane::new(&c.shares);
                // Stairs of lava are cut in old plateaus, not on the flanks of a volcano.
                ground.trap *= 1.0 - self.volcano.buried;
                ground
            },
            top_m: c.top_m + touch.lift_m,
            jitter: c.clim_jitter,
            rolling: lerp(rolling(c.local_drop) * (1.0 - touch.smooth), 1.0, touch.rough),
            warp: c.r_warp,
            free: (1.0 - held) * (1.0 - self.lake.map_or(0.0, |l| l.shore)),
        }
    }
}

/// What erosion starts from, for a square of pixels of a face (see `terrain::GroundFn`).
fn ground_square(
    world: &WorldSnapshot,
    terrain: &Terrain,
    noises: &Noises,
    face: u8,
    level: u8,
    x0: i32,
    y0: i32,
    side: usize,
) -> Vec<Ground> {
    ground_parts(world, terrain, noises, face, level, x0, y0, side, true)
}

/// Ground at one pixel, without the roughness.
#[allow(clippy::too_many_arguments)]
#[inline]
fn sparse_ground(world: &WorldSnapshot, terrain: &Terrain, noises: &Noises, flags: &CoarseFlags, face: u8, level: u8, x: i32, y: i32, c: &CoarseNode, hint: usize) -> Ground {
    let first = level == FIRST_LEVEL;
    let dir = pixel_dir(face, level, x, y);
            let touch = &world.rivers.coast.hand.at(fine_pixel_dir(face, level, x, y), flags.nyquist_freq);
            let f = lay_foundation(world, terrain, dir, fine_pixel_dir(face, level, x, y), c, hint, flags, noises, touch);
            if f.elev_m <= 0.0 {
                return Ground { base_m: f.elev_m, ..Ground::default() };
            }
            let site = f.site(c, touch);
            Ground {
                base_m: f.elev_m,
                uplift_m: if first {
                    uplift(&noises.ridge, dir, &site, flags.nyquist_freq, world.rivers.coast.held)
                } else if level == CREST_LEVEL && world.rivers.coast.held > 0.0 {
                    crests(&site)
                } else {
                    0.0
                },
                rugged: (0.03 + 0.40 * smoothstep(60.0, 1500.0, f.elev_m) * site.rolling + 0.60 * site.alpine).min(1.0)
                    * (1.0 - 0.80 * f.volcano.smooth)
                    * site.free,
                walls: f.river.walls,
                active: smoothstep(0.0, 25.0, f.elev_m)
                    * (1.0 - f.lake.map_or(0.0, |l| l.shore))
                    * (1.0 - f.river.firm)
                    * (1.0 - f.volcano.basin)
                    * (1.0 - 0.5 * f.volcano.smooth),
                noise: 0.0,
                warp: [0.0; 2],
                suite: suite_of(&c.shares, true, &f.volcano),
                top_m: site.top_m + crumple_m(&noises.ridge, fine_pixel_dir(face, level, x, y), c.folding, flags.nyquist_freq),
            }
}

/// Ground at one pixel, from that of the pixels around (see `sparse_ground`), whose square of `half` per side
/// starts at `(sx, sy)`.
#[allow(clippy::too_many_arguments)]
#[inline]
fn dense_ground(noises: &Noises, flags: &CoarseFlags, sparse: &[Ground], (sx, sy, half): (i32, i32, usize), face: u8, level: u8, x: i32, y: i32, rough: bool) -> Ground {
    let first = level == FIRST_LEVEL;
    // Roughness ~5 pixels wide, different at every level.
    let rough_freq = 0.17 / flags.pixel_rad;
    let shift = Vec3::new(3.71, 1.93, 5.17) * f32::from(level);
    let (cy, odd_y) = ((y.div_euclid(2) - sy) as usize, y.rem_euclid(2) as usize);
    let (cx, odd_x) = ((x.div_euclid(2) - sx) as usize, x.rem_euclid(2) as usize);
    let at = cy * half + cx;
    let (a, b) = (&sparse[at], &sparse[at + odd_x]);
    let (c, d) = (&sparse[at + odd_y * half], &sparse[at + odd_y * half + odd_x]);
    let mean = |f: fn(&Ground) -> f32| 0.25 * (f(a) + f(b) + f(c) + f(d));
    let mut out = Ground {
        base_m: mean(|g| g.base_m),
        uplift_m: mean(|g| g.uplift_m),
        rugged: mean(|g| g.rugged),
        active: mean(|g| g.active),
        walls: Walls { floor_m: mean(|g| g.walls.floor_m), ceil_m: mean(|g| g.walls.ceil_m), grip: mean(|g| g.walls.grip), lift: mean(|g| g.walls.lift) },
        noise: 0.0,
        warp: [0.0; 2],
        suite: a.suite,
        top_m: mean(|g| g.top_m),
    };
    if rough && !first && out.rugged > 0.0 {
        let at = fine_pixel_dir(face, level, x, y);
        let moved = |o: [f32; 3]| [at[0] + f64::from(o[0]), at[1] + f64::from(o[1]), at[2] + f64::from(o[2])];
        let turn = |o: f32| (moved([o - shift.x, 2.0 * o - shift.y, -o - shift.z]), f64::from(0.55 * rough_freq));
        let grain = (moved([shift.x, shift.y, shift.z]), f64::from(rough_freq));
        let [a, b, noise] = noises.valley.fbm_fine_pairs(&noises.micro, [turn(1.7), turn(-4.3), grain], 2.1, 0.5);
        out.warp = [a, b].map(|w| w * out.active);
        out.noise = noise;
    }
    out
}

/// The same, whose roughness is only worked out if `rough`.
#[allow(clippy::too_many_arguments)]
fn ground_parts(
    world: &WorldSnapshot,
    terrain: &Terrain,
    noises: &Noises,
    face: u8,
    level: u8,
    x0: i32,
    y0: i32,
    side: usize,
    rough: bool,
) -> Vec<Ground> {
    prepare_rills(world, terrain, noises, face, level, x0, y0, side);
    let grid = CoarseGrid::new(world, noises, face, level, x0, y0, side);

    // Everything but the roughness is smooth enough to be evaluated every other pixel. Even pixels
    // of the face are the ones evaluated, so that neighboring squares agree.
    let (sx, sy) = (x0.div_euclid(2), y0.div_euclid(2));
    let half = side / 2 + 2;
    let mut sparse = crate::terrain::blank_ground(half * half);
    sparse.par_chunks_exact_mut(half).enumerate().for_each(|(j, row)| {
        let y = (sy + j as i32) * 2;
        let line = grid.line(y);
        let mut hint = world.mesh.nearest_cell(pixel_dir(face, level, sx * 2, y));
        for (i, out) in row.iter_mut().enumerate() {
            let x = (sx + i as i32) * 2;
            let c = grid.node(&line, x);
            hint = world.mesh.nearest_cell_from(pixel_dir(face, level, x, y), hint);
            *out = sparse_ground(world, terrain, noises, &grid.flags, face, level, x, y, &c, hint);
        }
    });

    let mut out = crate::terrain::blank_ground(side * side);
    out.par_chunks_exact_mut(side).enumerate().for_each(|(j, row)| {
        for (i, out) in row.iter_mut().enumerate() {
            *out = dense_ground(noises, &grid.flags, &sparse, (sx, sy, half), face, level, x0 + i as i32, y0 + j as i32, rough);
        }
    });
    crate::terrain::recycle_ground(sparse);
    out
}

/// Evaluates terrain & hydrology at `dir` on the sphere, combining interpolated coarse fields, the
/// eroded relief and band-limited detail.
#[inline]
fn evaluate_point_fast(
    world: &WorldSnapshot,
    terrain: &Terrain,
    dir: Vec3,
    c: &CoarseNode,
    nearest_cell: usize,
    level: u8,
    flags: &CoarseFlags,
    noises: &Noises,
    eroded: Eroded,
    slope: f32,
    fine_dir: [f64; 3],
    // Whether to add the strokes that rivers have yet to follow
    late: bool,
) -> SampledPoint {
    let Noises { macro_: n_macro, ridge: n_ridge, valley: n_valley, micro: n_micro } = noises;
    let stress = c.stress;
    let wind_speed_ms = c.wind_speed_ms;
    let pressure_hpa = c.pressure_hpa;
    let mut temp_c = c.temp_c;
    let mut moisture = c.moisture;
    let rough = world.params.tectonics.relief_roughness;
    let nyq = flags.nyquist_freq;

    // What rivers know was changed by hand
    let touch = &world.rivers.coast.hand.at(fine_dir, nyq);
    let now = world.hand.at(fine_dir, nyq);
    let foundation = lay_foundation(world, terrain, dir, fine_dir, c, nearest_cell, flags, noises, touch);
    let site = foundation.site(c, touch);
    let Foundation { mut elev_m, coast_m, volcano, river, lake, jut, crag, grade, made } = foundation;
    // A biome painted by hand brings its climate along, on land.
    let warmer_c = if elev_m > 0.0 { (now.temp_c - temp_c) * now.settled } else { 0.0 };
    if elev_m > 0.0 {
        temp_c += warmer_c;
        moisture = lerp(moisture, now.moisture, now.settled);
    }
    let mut lake_depth = lake.map_or(1.0, |l| l.depth);
    // Height above the sea before erosion, which grows steadily from the shoreline
    let mut coast = Coast { above_m: coast_m, crag, grade, away_m: FAR_FROM_SHORE_M.copysign(elev_m), ..Coast::default() };
    let mut river_water = 0.0f32;
    let mut landform = Sculpted::default();

    if elev_m <= 0.0 {
        // 2b. High-detail Marine Bathymetry: submarine ridges, fracture zones, seamounts,
        // continental slope canyons, coral reef shelves & 10m-scale seafloor micro-topography!
        let sea_dir = (dir + c.sea_warp * 0.028).normalize();
        let depth = -elev_m;
        let deep_mask = smoothstep(180.0, 1600.0, depth);
        let shelf_mask = 1.0 - smoothstep(40.0, 650.0, depth);
        let slope_mask = smoothstep(120.0, 700.0, depth) * (1.0 - smoothstep(2200.0, 4200.0, depth));

        // Submarine mountain ridges, abyssal fracture scarps & volcanic seamounts
        let sea_ridge_raw = if flags.sea_ridge_coarse {
            c.sea_ridge
        } else {
            n_ridge.ridged_band(sea_dir, 6, 20.0, 2.16, 0.55, nyq)
        };
        let sea_ridge = if sea_ridge_raw > 0.0 { sea_ridge_raw.powf(1.38) } else { 0.0 };

        let seamount_lift = if deep_mask > 0.0 {
            let seamount_n = if flags.seamount_coarse {
                c.seamount_n
            } else {
                n_valley.ridged_band(sea_dir + Vec3::new(4.2, 8.1, 1.7), 5, 36.0, 2.15, 0.54, nyq)
            };
            let sm = smoothstep(0.66, 0.96, seamount_n);
            if sm > 0.0 { sm.powf(1.7) * 1650.0 * deep_mask } else { 0.0 }
        } else {
            0.0
        };
        let fracture_relief = if deep_mask > 0.0 {
            // Sediment buries the relief of old crust under flat plains; it stays bare near ridges.
            let bare = 0.22 + 0.78 * smoothstep(0.03, 0.40, stress.abs());
            (sea_ridge - 0.26) * bare * (1250.0 + 550.0 * stress.abs()) * deep_mask * (0.45 + 0.55 * rough)
        } else {
            0.0
        };

        // Deeply incised submarine canyons cutting across the continental slope
        let canyon_w = slope_mask * 1.15 + deep_mask * 0.45;
        let canyon_carve = if canyon_w > 0.0 {
            let cv_raw = if flags.canyon_v_coarse {
                c.canyon_v
            } else {
                n_valley.ridged_band(sea_dir, 5, 32.0, 2.18, 0.54, nyq)
            };
            let canyon_v = (1.0 - cv_raw).max(0.0);
            let c1 = if canyon_v > 0.0 { canyon_v.powf(1.9) * 680.0 } else { 0.0 };
            let c2 = if 125.0 < nyq {
                let canyon_sec = (1.0 - n_micro.ridged_band(dir, 5, 125.0, 2.15, 0.52, nyq)).max(0.0);
                if canyon_sec > 0.0 { canyon_sec.powf(2.2) * 190.0 } else { 0.0 }
            } else {
                0.0
            };
            (c1 + c2) * canyon_w
        } else {
            0.0
        };

        // Shallow shelf sandbars, coral reefs, submerged shoals & tidal channels
        let shelf_detail = if shelf_mask > 0.0 && 68.0 < nyq {
            let reef_n = n_ridge.ridged_band(dir + Vec3::new(1.4, 5.2, 8.9), 5, 68.0, 2.15, 0.54, nyq);
            (reef_n - 0.35) * 140.0 * shelf_mask * (0.5 + 0.5 * rough)
        } else {
            0.0
        };

        // Fine abyssal hills & seafloor rocky micro-relief
        let micro_lift = if 220.0 < nyq {
            let sea_micro = n_micro.fbm_band(dir + Vec3::new(3.8, 9.2, 5.1), 5, 220.0, 2.15, 0.53, nyq);
            sea_micro * (95.0 * (0.25 + 0.75 * deep_mask) + 32.0 * shelf_mask)
        } else {
            0.0
        };

        // Plate boundaries: trenches, rifts & transform faults, away from the continental shelf
        let deep = smoothstep(150.0, 1300.0, depth);
        let fault = if deep > 0.0 {
            let near = if world.rivers.coast.held > 0.0 { world.plate_mesh.nearest_cell(dir) } else { nearest_cell };
            world.faults.relief_m(&world.plate_mesh, n_ridge, dir, near, nyq) * deep
        } else {
            0.0
        };
        // The bottom slopes down gently from the beach.
        let offshore = smoothstep(0.0, 45.0, depth);
        // Shoals never fill it up: cut off at the level of the sea, they would lie in wide flats under a hand of water.
        // Off a gentle coast, the shelf would lie for miles under a hand of water: waves have swept it deeper.
        let swept_m = if volcano.reef.is_some() { 0.0 } else { 11.0 * (1.0 - (-depth / 3.5).exp()) };
        elev_m -= swept_m;
        let shoal_m = -0.01 - 0.20 * depth - 0.8 * swept_m;
        elev_m = (elev_m + (seamount_lift + fracture_relief - canyon_carve + shelf_detail + micro_lift) * offshore).min(shoal_m);
        elev_m = (elev_m + fault).clamp(-11_000.0, shoal_m);

        // Ultra-fine 10-meter scale seafloor rocks, hydrothermal scarps, reef ledges & sand ripples (LoD 7..15)
        if level >= 7 && 960.0 < nyq {
            let ultra_ridge = n_ridge.ridged_band(dir + Vec3::new(7.4, 1.9, 6.2), 4, 960.0, 2.15, 0.53, nyq);
            let ultra_grain = if 2200.0 < nyq {
                n_micro.fbm_band(dir + Vec3::new(4.5, 8.7, 2.1), 4, 2200.0, 2.12, 0.51, nyq)
            } else {
                0.0
            };
            let amp = (28.0 * deep_mask + 12.0 * shelf_mask) * (0.4 + 0.6 * rough);
            elev_m = (elev_m + ((ultra_ridge - 0.35) * amp + ultra_grain * (amp * 0.5)) * offshore).min(shoal_m);
        }
        // The shore goes on under water: same sand, same rocks.
        if coast.above_m > -90.0 {
            coast.lay(c, noises, fine_dir, nyq, jut, &volcano, &river, 0.0, (temp_c, moisture));
        }
    }

    let mut water_kind: u8 = 0;
    let mut riparian: f32 = 0.0;
    let mut valley: f32 = 0.0;
    let mut alpine_t: f32 = 0.0;
    let mut salt: f32 = 0.0;
    let (mut micro, mut bed) = (Micro::default(), Bed::default());

    if elev_m > 0.0 {
        // 3. Eroded relief: before the first eroded level, the bare uplift stands in.
        let mut relief = if level < FIRST_LEVEL { 0.7 * uplift(n_ridge, dir, &site, nyq, world.rivers.coast.held) } else { eroded.relief_m };
        let height = 0.46 * elev_m + 200.0;
        // Glaciers widen valley floors and steepen their walls.
        if c.glacial > 0.0 && relief < 0.0 {
            let x = (-relief / height).min(1.0);
            relief += (-x.powf(0.78) * height - relief) * 0.7 * c.glacial * site.alpine * site.free;
        }
        // Floodplains & deltas are flat.
        let flat = 1.0 - river.firm.max(river.delta);
        // Valley floors level off gently above the lowest altitude of the region.
        let above = elev_m + relief * flat - 0.15 * elev_m;
        let ease = 0.05 * elev_m;
        elev_m = (0.15 * elev_m + 0.5 * (above + (above * above + ease * ease).sqrt())).max(1.0);
        landform = sculpt(n_ridge, dir, fine_dir, &site, elev_m, slope, temp_c, moisture, nyq, now.sand);
        // A brook falls into a sinkhole or fills it: none opens along running water.
        if landform.doline > 0.0 {
            let along = smoothstep(-260.0, -90.0, river.wade_m);
            landform.lift_m += (landform.doline * 26.0).min(0.6 * elev_m) * along;
            landform.doline *= 1.0 - along;
        }
        elev_m = (elev_m + landform.lift_m).max(1.0);
        valley = site.alpine * smoothstep(0.0, 0.5, -relief / height);
        alpine_t = site.alpine;

        {
            if river.valley > 0.0 {
                let thicket = 0.55 + 0.9 * n_micro.fbm_band(dir, 5, 1500.0, 2.2, 0.6, nyq);
                riparian = (0.60 * thicket.clamp(0.0, 1.2) * river.banks).max(0.16 * river.corridor) * (1.0 - smoothstep(1400.0, 2700.0, elev_m));
            }
            // Rivers of the coldest regions stay frozen under the snow.
            let water = river.water.max(river.oxbow).max(river.rill);
            river_water = water * smoothstep(-9.0, -4.0, temp_c);

            // Lakes of the simulation, drawn over the rivers that cross them
            if volcano.lake && volcano.basin > 0.5 {
                water_kind = 2;
                river_water = 0.0;
            }
            if let Some(lake) = lake {
                let lush = if lake.closed { 0.10 } else { 0.40 };
                riparian = riparian.max(lake.shore * lush);
                // Rivers end where the lake begins.
                river_water *= 1.0 - smoothstep(0.75, 1.0, lake.shore);
                if lake.water && (temp_c > ICE_SHEET_C || touch.lake > 0.5) {
                    water_kind = if lake.closed || temp_c < 0.0 { 3 } else { 2 };
                    river_water = 0.0;
                }
            }

            // Lakes behind the moraines of old glaciers
            if river.pool > 0.5 && temp_c > ICE_SHEET_C {
                water_kind = 2;
                river_water = 0.0;
            }

            // Gentle coastal plain & beach grading near sea level
            if elev_m < 140.0 {
                let beach_t = elev_m / 140.0;
                elev_m = beach_t.powf(1.20) * 140.0;
            }
            // Where waves meet hard rock or chalk, they undercut it: the land will end in a cliff.
            if c.sea > 0.01 && elev_m < 190.0 {
                let quiet = (1.0 - river.valley.max(river.corridor).max(river.delta).max(river.firm)) * (1.0 - lake.map_or(0.0, |l| l.shore));
                let n = fine_band(n_macro, [fine_dir[0] + 3.7, fine_dir[1] + 8.9, fine_dir[2] + 5.2], 3, 150.0, 2.1, 0.5, nyq);
                let share = |s: Suite| c.shares[s as usize];
                let gentle = share(Suite::CoalBasin) + share(Suite::EvaporiteBasin) + 0.5 * share(Suite::SandstonePlatform);
                coast.bold = smoothstep(-0.01, 0.13, n + 0.16 * share(Suite::ChalkBasin) - 0.16 * gentle)
                    * smoothstep(0.01, 0.06, c.sea) * smoothstep(0.12, 0.4, rolling(c.local_drop)) * quiet * (1.0 - made);
                coast.top_m = 16.0 + 210.0 * n.clamp(0.0, 0.5) + 0.30 * elev_m;
                if coast.above_m < 60.0 {
                    coast.lay(c, noises, fine_dir, nyq, jut, &volcano, &river, lake.map_or(0.0, |l| l.shore), (temp_c, moisture));
                }
            }
            riparian = riparian.max(river.delta * 0.9);
            salt = world.lakes.salt_at(&world.mesh, n_macro, dir, nearest_cell, nyq);

            // Every river runs at the bottom of its valley, and the ground rises away from it.
            let open = river.delta.max(lake.map_or(0.0, |l| l.shore));
            let walled = river.walls.hold(elev_m).max(1.0);
            // Rills are traced on a coarser ground: where it differs from this one, the relief rules.
            // They never raise it, cut only a few meters, and vanish where they would leave it.
            let cut = river.ravine.hold(walled) - walled;
            river_water *= 1.0 - river.rill_only() * smoothstep(5.0, 16.0, cut.abs());
            let walled = (walled + cut.clamp(-RILL_CUT_M, 0.0) * (1.0 - smoothstep(5.0, 16.0, cut.abs()))).max(1.0);
            elev_m += (walled - elev_m) * (1.0 - open);

            // Large rivers of plains never run above the ground around them.
            if river.shoulder_m > elev_m {
                elev_m += (river.shoulder_m - elev_m) * (1.0 - open);
            }
            // Plains roll gently, and rivers have cut their way through these low hills.
            let plain = (1.0 - smoothstep(150.0, 600.0, c.local_drop)) * (1.0 - site.alpine) * (1.0 - touch.smooth);
            let calm = open.max(river.pool_shore).max(salt).max(landform.dune);
            if plain * (1.0 - calm) > 0.0 {
                let radius_m = world.params.planet.radius_km * 1000.0;
                let hill = micro::hills(n_micro, fine_dir, flags.pixel_rad * radius_m, radius_m, river.side_m, river.wade_m, river.half_m);
                elev_m += hill * plain * (1.0 - calm) * smoothstep(0.5, 5.0, elev_m);
            }

            let river_bed = elev_m;

            // Below the last level of simulated erosion: hummocks, rocks & river beds.
            let place = Place {
                pixel_m: flags.pixel_rad * world.params.planet.radius_km * 1000.0,
                radius_m: world.params.planet.radius_km * 1000.0,
                slope,
                rocky: (0.8 * site.alpine * smoothstep(1500.0, 3200.0, elev_m)).max(0.5 * landform.mesa).max(0.8 * landform.dome).max(0.35 * (1.0 - smoothstep(0.10, 0.30, moisture)))
                    * (1.0 - landform.dune),
                dry: (1.0 - river_water.max(river.pool_shore).max(river.channel).max(salt).max(river.delta * 0.7)) * (1.0 - lake.map_or(0.0, |l| l.shore)),
            };
            micro = micro::ground(n_micro, fine_dir, &place);
            elev_m += micro.lift_m;
            if river_water > 0.0 || river.wade_m > -200.0 {
                bed = micro::river_bed(n_micro, fine_dir, &place, river.wade_m, river.half_m);
            }

            // Whatever the details above, water only goes down: the bed has the last word.
            if river.valley > 0.0 {
                elev_m += (river_bed - elev_m) * river.floodplain;
                let bed_m = river.graded_m.min(river.walls.ceil_m).max(0.5);
                // Brooks of plains only ever dig, from the ground as it is.
                let brook = river.flat * (1.0 - river.firm);
                let bed_m = lerp(bed_m, bed_m.min(elev_m - 1.2), brook);
                elev_m += (bed_m - elev_m) * river.channel;
                elev_m = elev_m.max(0.5);
            }
            // Shores slope down to a perfectly flat lake.
            elev_m += (river.pool_m.max(1.0) - elev_m) * river.pool_shore;
            if let Some(lake) = lake {
                elev_m = (elev_m + (lake.level_m - elev_m) * lake.shore).max(1.0);
            }
            // Its hollows never go down to the sea: they would be puddles of it, far from any shore.
            if elev_m < 0.5 {
                elev_m = 0.5 * ((elev_m - 0.5) / 0.5).max(-3.0).exp();
            }
        }
    }

    // The ground moves with all that it bears until rivers are worked out again.
    let mut late_m = 0.0;
    if late && world.water_is_late() {
        let even_m = lerp(elev_m, c.base_elev + touch.lift_m, (now.smooth - touch.smooth).max(0.0));
        late_m = even_m + now.lift_m - touch.lift_m - elev_m;
        elev_m += late_m;
        coast.above_m += late_m;
        if let Some(lake) = world.ponds.sample(dir, f32::MAX, now.lake).filter(|_| elev_m > 0.0) {
            elev_m += (lake.level_m - elev_m) * lake.shore;
            if lake.water {
                (water_kind, river_water, lake_depth) = (if temp_c < 0.0 { 3 } else { 2 }, 0.0, lake.depth);
            }
        } else if now.lake < -0.5 {
            water_kind = 0;
        }
    }

    let suite = suite_of(&c.shares, elev_m > 0.0 || (coast.above_m > -12.0 && c.sea < 0.98), &volcano);
    let exposure = Exposure {
        suite,
        depth_m: if suite == Suite::OceanFloor {
            // Mud drapes the sea floor, except on steep & young ridges.
            let bare = smoothstep(0.05, 0.5, c.stress.abs()) * 200.0;
            (0.12 * (elev_m - c.base_elev - touch.lift_m - late_m)).clamp(-60.0, 160.0) + bare - 540.0
        } else { site.top_m + late_m + crumple_m(n_ridge, fine_dir, c.folding, nyq) - elev_m },
        cover: cover_of(elev_m, &volcano, &river, &landform, salt, c, alpine_t, slope),
        ..Exposure::default()
    }
    .with_karst(landform.karst, elev_m);

    // Local altitude lapse rate adjustment + subtle organic micro-climate noise. Climates know the ground as it was
    // before any change by hand.
    let d_elev_km = (elev_m.max(0.0) - c.base_elev.max(0.0)) / 1000.0;
    temp_c = temp_c - d_elev_km * world.params.climate.lapse_rate_c_per_km + c.clim_jitter * 1.4;
    if volcano.buried > 0.0 {
        // On an even cone, the tree line would be a perfect ring: ravines shelter trees, ash kills them.
        temp_c += volcano.buried * 5.0 * n_micro.fbm_band(dir, 4, 900.0, 2.2, 0.55, nyq);
    }
    // Mountains wring rain out of the air and feed their valleys with meltwater.
    let orographic = alpine_t / (1.0 - 0.9 * volcano.buried) * (0.26 + 0.16 * valley) * smoothstep(0.08, 0.34, moisture);
    moisture = (moisture + c.clim_jitter * 0.09 + riparian * 0.24 + orographic).clamp(0.0, 1.0);

    SampledPoint {
        elev_m,
        temp_c,
        season_temp_c: c.season_temp_c + warmer_c - d_elev_km * world.params.climate.lapse_rate_c_per_km + c.clim_jitter * 1.4,
        moisture,
        wind_speed_ms,
        pressure_hpa,
        nearest_cell,
        river: river_water,
        water_kind,
        riparian,
        alpine: alpine_t,
        plain: river.plain * river.valley,
        delta: river.delta,
        salt,
        glacial: c.glacial,
        order: river.order,
        line: river.line,
        lake_depth,
        salty: lake.is_some_and(|l| l.closed),
        fresh: if elev_m > 0.0 { 1.0 - river.salt } else { river.fresh * smoothstep(-9.0, -4.0, temp_c) },
        season_moisture: if warmer_c != 0.0 { lerp(c.season_moisture, now.moisture, now.settled) } else { c.season_moisture },
        river_size: river.size,
        flood: river.banks.max(river.corridor * 0.7),
        gravel: river.gravel * (elev_m > 0.0) as u8 as f32,
        log_flow: eroded.log_flow,
        volcano,
        form: landform,
        rock: exposure,
        coast,
        beach: Beach::default(),
        sea: c.sea,
        micro,
        bed,
        hand: now,
    }
}

impl Coast {
    /// What lies along the shore: sand, shingle, mud or bare rock.
    #[allow(clippy::too_many_arguments)]
    fn lay(&mut self, c: &CoarseNode, noises: &Noises, at: [f64; 3], nyq: f32, jut: f32, volcano: &Volcanic, river: &RiverSample, lake: f32, (temp_c, moisture): (f32, f32)) {
        let share = |s: Suite| c.shares[s as usize];
        let gentle = share(Suite::CoalBasin) + share(Suite::EvaporiteBasin) + 0.5 * share(Suite::SandstonePlatform);
        let shore = Shore {
            jut,
            drift: fine_band(&noises.macro_, [at[0] + 6.1, at[1] + 1.4, at[2] + 7.7], 3, 240.0, 2.2, 0.5, nyq),
            rolling: rolling(c.local_drop),
            bold: self.bold,
            soft: gentle.min(1.0),
            mud_mg_l: c.mud / c.sea.max(1e-3),
            temp_c,
            moisture,
            atoll: volcano.reef.is_some(),
        };
        // At sea, the limits of a delta would show on the bed.
        // The beach goes on to the very banks of the river, where it thins out.
        let bank = if river.half_m <= 0.0 { 0.0 } else { smoothstep(-60.0 - 0.8 * river.half_m, 0.0, river.wade_m) };
        let wet = if self.above_m > 0.0 { river.channel.max(river.delta).max(bank).max(filled(river)).max(lake) } else { 0.0 };
        self.beach_m = shore.width_m() * (1.0 - wet);
        self.shingle = shore.shingle();
        self.quiet = 1.0 - wet;
        self.lava = (share(Suite::VolcanicArc) * 0.6 + share(Suite::FloodBasalt) * 0.9 + volcano.buried).clamp(0.0, 0.92)
            * (volcano.reef.is_none() as u8 as f32);
        self.lime = (0.7 * share(Suite::CarbonatePlatform) + 0.5 * share(Suite::ChalkBasin) + 0.55 * smoothstep(22.0, 26.0, temp_c))
            .max(volcano.reef.is_some() as u8 as f32).min(1.0);
        // Without a beach, sheltered shores are muddy & ragged ones rocky.
        self.sand = smoothstep(2.0, 14.0, self.beach_m);
        self.mud = (shore.mangrove().max(wet) + 0.55 * (1.0 - smoothstep(0.15, 0.45, self.crag)) * (1.0 - self.bold)).min(1.0) * (1.0 - self.sand);
    }
}

/// Loose deposits & lava lying over the beds.
fn cover_of(elev_m: f32, volcano: &Volcanic, river: &RiverSample, form: &Sculpted, salt: f32, c: &CoarseNode, alpine: f32, slope: f32) -> Option<Rock> {
    if elev_m <= 0.0 {
        return None;
    }
    if volcano.reef.is_some() {
        Some(Rock::Reef)
    } else if volcano.cinder > 0.4 {
        Some(Rock::Scoria)
    } else if volcano.flow > 0.4 {
        Some(if matches!(volcano.kind, Some(VolcanoKind::Shield)) { Rock::Basalt } else { Rock::Andesite })
    } else if salt > 0.4 {
        Some(Rock::RockSalt)
    } else if form.dune > 0.4 {
        Some(Rock::Sand)
    } else if river.delta > 0.4 || (river.plain * river.valley > 0.4) || river.floodplain > 0.5 {
        Some(Rock::Alluvium)
    } else if form.dyke > 0.4 {
        Some(Rock::Dolerite)
    } else if c.glacial > 0.45 && alpine < 0.4 && slope < 0.12 && c.clim_jitter > -0.02 {
        Some(Rock::Till)
    } else {
        None
    }
}

/// What covers the ground at a point of land; `steep` is its slope (rise over run).
fn surface_at(world: &WorldSnapshot, dir: Vec3, s: &SampledPoint, steep: f32) -> Surface {
    strip_beach(settle(surface_site(world, dir, s, steep).surface(), s), s)
}

/// The biome painted by hand, but for snow & the bare rock of heights.
fn settle(mut g: Surface, s: &SampledPoint) -> Surface {
    if let Some(biome) = s.hand.biome.filter(|_| s.hand.settled > 0.5 && !matches!(g.biome, Biome::AlpineMeadow | Biome::AlpineRock | Biome::AlpineSnow)) {
        g.biome = biome;
    }
    g
}

/// Nothing grows on a beach, but it belongs to the climate & biome behind it. The brush has the last word.
fn strip_beach(mut g: Surface, s: &SampledPoint) -> Surface {
    let left = 1.0 - s.beach.share;
    g.trees = by_hand(g.trees * left, s.hand.trees);
    g.grass = by_hand(g.grass * left, s.hand.grass);
    g.productivity *= left;
    g.permanent_snow = by_hand(f32::from(g.permanent_snow), s.hand.snow) > 0.5;
    if s.beach.share > 0.5 && !g.permanent_snow {
        // Hardly any soil between stones
        g.soil = if s.beach.shingle > 0.5 { Soil::Leptosol } else { Soil::Arenosol };
    }
    g
}

fn surface_site(world: &WorldSnapshot, dir: Vec3, s: &SampledPoint, steep: f32) -> SurfaceSite {
    let around = world.mesh.smooth_weights(dir, s.nearest_cell);
    let cycle = YearCycle::blend(around.iter().map(|&(i, w)| (world.annual_climate.cycle[i], w)));
    let home = s.hand.biome.and_then(|b| b.home(dir.y > 0.0));
    SurfaceSite {
        elev_m: s.elev_m,
        temp_c: s.temp_c,
        rain_mm: precipitation_mm(s.moisture),
        cycle: home.map_or(cycle, |h| YearCycle::blend([(cycle, 1.0 - s.hand.settled), (h.cycle, s.hand.settled)].into_iter())),
        slope: steep,
        alpine: s.alpine,
        alluvium: s.plain.max(s.flood),
        delta: s.delta,
        salt: s.salt,
        sand: s.form.dune,
        lava: s.volcano.fresh.max(s.volcano.flow),
        ash: smoothstep(0.05, 0.35, s.volcano.summit).max(s.volcano.cinder),
    }
}

/// State of the sea at a point, from the sea cells around only.
#[derive(Clone, Copy, Default)]
struct SeaPoint {
    /// Temperature of the air above it in the coldest & warmest months.
    coldest_c: f32,
    warmest_c: f32,
    /// How well corals would grow in shallow water, and how much of a reef lies here.
    suitable: f32,
    reef: f32,
    sediment_mg_l: f32,
}

fn sea_at(world: &WorldSnapshot, dir: Vec3, s: &SampledPoint) -> SeaPoint {
    let mut out = SeaPoint::default();
    let mut total = 0.0f32;
    for (i, w) in world.mesh.smooth_weights(dir, s.nearest_cell) {
        if w <= 0.0 || world.elevation.elevation_m[i] > 0.0 {
            continue;
        }
        let (t, year) = (world.annual_climate.temperature_c[i], &world.annual_climate.cycle[i].warmth_c);
        out.coldest_c += w * (t + year.iter().copied().fold(f32::MAX, f32::min));
        out.warmest_c += w * (t + year.iter().copied().fold(f32::MIN, f32::max));
        out.suitable += w * world.surface.reef[i];
        out.sediment_mg_l += w * world.surface.sediment_mg_l[i];
        total += w;
    }
    if total < 1e-3 {
        // Inlet too small for the simulation
        return SeaPoint { coldest_c: s.temp_c, warmest_c: s.temp_c, ..SeaPoint::default() };
    }
    let k = 1.0 / total;
    out.coldest_c *= k;
    out.warmest_c *= k;
    out.suitable *= k;
    out.sediment_mg_l *= k;
    if world.rivers.coast.pools.lagoon_at(dir) {
        out.suitable = 0.0;
    }
    out.reef = smoothstep(0.35, 0.65, out.suitable) * reef_light(-s.elev_m);
    out
}

/// Smooth continuous land biome coloration (eliminates hard categorical seams when zoomed in).
#[inline]
fn smooth_land_color(h: f32, t: f32, m: f32) -> [u8; 3] {
    // 1. Cold polar / tundra / boreal band
    let cold_dry = [146, 156, 134]; // tundra
    let cold_wet = [52, 92, 66];    // taiga / boreal forest
    let cold_col = lerp_rgb(cold_dry, cold_wet, smoothstep(0.18, 0.45, m));

    // 2. Temperate band: desert -> steppe/grassland -> forest -> rainforest
    let temp_col = if m < 0.32 {
        lerp_rgb([214, 188, 138], [156, 168, 96], smoothstep(0.18, 0.32, m))
    } else if m < 0.62 {
        lerp_rgb([156, 168, 96], [68, 122, 64], smoothstep(0.32, 0.62, m))
    } else {
        lerp_rgb([68, 122, 64], [34, 96, 62], smoothstep(0.62, 0.88, m))
    };

    // 3. Tropical / warm band: desert -> savanna -> seasonal forest -> rainforest
    let trop_col = if m < 0.34 {
        lerp_rgb([226, 194, 138], [174, 164, 94], smoothstep(0.22, 0.34, m))
    } else if m < 0.62 {
        lerp_rgb([174, 164, 94], [74, 130, 56], smoothstep(0.34, 0.62, m))
    } else {
        lerp_rgb([74, 130, 56], [28, 92, 42], smoothstep(0.62, 0.86, m))
    };

    // Blend across temperature smoothly
    let mut c = if t < 7.0 {
        lerp_rgb(cold_col, temp_col, smoothstep(1.0, 7.0, t))
    } else {
        lerp_rgb(temp_col, trop_col, smoothstep(15.0, 22.0, t))
    };

    // High-altitude alpine rock blend
    if h > 2200.0 {
        c = lerp_rgb(c, [124, 116, 108], smoothstep(2200.0, 3100.0, h) * 0.82);
    }
    c
}

#[inline]
fn outline_coast(c: [u8; 3], coast: bool) -> [u8; 3] {
    if coast { lerp_rgb(c, [14, 20, 32], 0.35) } else { c }
}

/// Mean color of the cells around `p` that `keep` accepts, if there are any.
#[inline]
fn blend_cells(
    world: &WorldSnapshot,
    p: Vec3,
    nearest: usize,
    keep: impl Fn(usize) -> bool,
    color: impl Fn(usize) -> [u8; 3],
) -> Option<[u8; 3]> {
    let (mut sum, mut total) = ([0.0f32; 3], 0.0f32);
    for (i, w) in world.mesh.smooth_weights(p, nearest) {
        if w > 0.0 && keep(i) {
            let c = color(i);
            (0..3).for_each(|k| sum[k] += f32::from(c[k]) * w);
            total += w;
        }
    }
    (total > 1e-3).then(|| sum.map(|v| (v / total) as u8))
}

/// Color of bare rock, with its beds. `drop_m` is the height that a pixel covers.
fn rock_color(s: &SampledPoint, lie: &Lie, drop_m: f32) -> [u8; 3] {
    let beds = Exposure { depth_m: s.rock.depth_m + lie.patches.stray_m(), ..s.rock };
    let mut c = beds.face_color(drop_m.max(2.0), lie.steep, s.moisture, s.temp_c, &lie.patches).map(|v| v.clamp(0.0, 255.0) as u8);
    if matches!(s.rock.cover, Some(Rock::Dolerite)) {
        c = weathered(Rock::Dolerite.info().color.map(f32::from)).map(|v| v as u8);
    }
    c
}

/// Color of a pixel: what covers the ground, and the rock that shows through it.
#[derive(Clone, Copy)]
struct Paint {
    ground: [u8; 3],
    rock: [u8; 3],
    /// Share of bare rock, in `[0, 1]`.
    bare: f32,
    mantle: Mantle,
}

impl Paint {
    fn plain(c: [u8; 3]) -> Self {
        Self { ground: c, rock: c, bare: 0.0, mantle: Mantle::default() }
    }

    fn map(self, f: impl Fn([u8; 3]) -> [u8; 3]) -> Self {
        Self { ground: f(self.ground), rock: f(self.rock), ..self }
    }

    fn lerp(self, to: [u8; 3], t: f32) -> Self {
        self.map(|c| lerp_rgb(c, to, t))
    }

    /// Something that hides ground & rock alike.
    fn hide(self, to: [u8; 3], t: f32) -> Self {
        Self { bare: self.bare * (1.0 - t.clamp(0.0, 1.0)), ..self.lerp(to, t) }
    }

    /// Something that lies on the ground & in the hollows of the rock, which keeps its own color.
    fn cover(self, with: [u8; 3], share: f32) -> Self {
        let bare = self.bare * (1.0 - share);
        Self { ground: lerp_rgb(self.ground, with, share / (1.0 - bare).max(1e-3)), bare, ..self }
    }

    fn flat(self) -> [u8; 3] {
        lerp_rgb(self.ground, self.rock, self.bare)
    }
}

#[inline]
fn color_for_sample(
    world: &WorldSnapshot,
    n_macro: &Noise3D,
    dir: Vec3,
    s: &SampledPoint,
    layer: RenderLayer,
    slope: f32,
    // Plants around, and the size of a pixel (m)
    (cover, pixel_m): (Option<Cover>, f32),
    lie: &Lie,
    // On the shoreline
    coast: bool,
) -> Paint {
    // Bare ground that waves wash, the same on both sides of the shoreline
    let strand_paint = || {
        let wet = s.beach.wet.max(smoothstep(16.0, 3.0, s.coast.away_m) * smoothstep(14.0, 6.0, pixel_m));
        let rock = weathered(s.rock.blend(60.0).color);
        // Dark with algae where it is always damp
        let rock = lerp_rgb(rock.map(|c| c.clamp(0.0, 255.0) as u8), [58, 56, 48], 0.50 * wet);
        let gravel = lerp_rgb(rock, [128, 120, 104], 0.55);
        let mud = scale_rgb([124, 112, 88], 1.0 - 0.22 * wet);
        let firm = (1.0 - s.coast.sand) * (1.0 - s.coast.mud);
        let ground = lerp_rgb(lerp_rgb(gravel, mud, s.coast.mud), beach::color(&SampledPoint { beach: Beach { wet, shingle: s.coast.shingle, ..s.beach }, ..*s }), s.coast.sand);
        (ground, rock, firm * smoothstep(0.15, 0.55, s.coast.crag.max(s.coast.bold)))
    };
    let plain = match layer {
        RenderLayer::Physical => {
            if s.elev_m <= 0.0 {
                let mut c = sea_floor_color(s.elev_m);
                // Highlight steep submarine ridges, canyon walls, seamount peaks & reef terraces
                if slope > 0.18 {
                    let ridge_t = smoothstep(0.18, 0.62, slope);
                    let highlight = if s.elev_m > -260.0 {
                        [134, 224, 216] // sunlit shallow reef / sandbar ledge
                    } else {
                        [56, 124, 176]  // exposed submarine ridge / seamount scarp
                    };
                    c = lerp_rgb(c, highlight, ridge_t * 0.36);
                }
                if reef_light(-s.elev_m) > 0.0 {
                    c = lerp_rgb(c, [158, 206, 176], 0.40 * sea_at(world, dir, s).reef);
                }
                // The ground of the shore goes on under the first meters of water: no line of blue runs along the land.
                if s.coast.strand > 0.0 && s.elev_m > -14.0 {
                    let (ground, rock, firm) = strand_paint();
                    let near = (s.elev_m / 5.0).exp();
                    return Paint { ground: lerp_rgb(c, ground, near), rock, bare: firm * (s.elev_m / 5.0).exp() * smoothstep(-0.25, 0.15, lie.patches.ragged + 0.3 * s.coast.crag), mantle: Mantle::default() };
                }
                c
            } else if s.water_kind == 2 {
                lerp_rgb(LAKE_SHORE_COLOR, LAKE_COLOR, s.lake_depth)
            } else if s.water_kind == 3 {
                // Salt water, or fresh water that freezes little by little
                let ice = smoothstep(0.5, -4.0, s.temp_c);
                let water = if s.salty { SALT_LAKE_COLOR } else { lerp_rgb(LAKE_SHORE_COLOR, LAKE_COLOR, s.lake_depth) };
                lerp_rgb(water, SEA_ICE_COLOR, ice)
            } else {
                let mut c = smooth_land_color(s.elev_m, s.temp_c, s.moisture);
                // Woods & meadows
                if let Some(cover) = cover {
                    c = cover.paint(c, pixel_m, s.hand.trees, s.hand.grass);
                }

                // Lush dark-emerald riparian forests hugging river valleys & lake basins
                if s.riparian > 0.15 && s.temp_c > -1.0 {
                    let lush = smoothstep(0.15, 0.78, s.riparian) * smoothstep(-1.0, 8.0, s.temp_c);
                    c = lerp_rgb(c, [32, 86, 44], lush * 0.62 * cover.map_or(1.0, |p| lerp(0.45, 1.0, p.wood())));
                }

                // Silty, farmed-looking floodplains
                if s.plain > 0.05 && s.temp_c > 0.0 {
                    c = lerp_rgb(c, ALLUVIAL_COLOR, s.plain * 0.55 * smoothstep(0.0, 6.0, s.temp_c));
                }

                // Warm terracotta / ochre geological contrast on drier plateaus & rocky uplands
                if s.elev_m > 320.0 && s.moisture < 0.52 && s.temp_c > 0.0 {
                    let arid_t = (1.0 - smoothstep(0.18, 0.52, s.moisture))
                        * smoothstep(320.0, 1450.0, s.elev_m) * smoothstep(0.0, 6.0, s.temp_c)
                        * (1.0 - 0.85 * s.alpine);
                    c = lerp_rgb(c, [198, 142, 104], arid_t * 0.42);
                }

                // Subtle vertical richness: darker montane forest belts before alpine rock
                if s.elev_m > 550.0 && s.elev_m < 2300.0 {
                    let montane = smoothstep(550.0, 1400.0, s.elev_m) * (1.0 - smoothstep(1700.0, 2300.0, s.elev_m));
                    c = lerp_rgb(c, [42, 74, 46], montane * 0.34 * smoothstep(0.22, 0.60, s.moisture));
                }

                if s.delta > 0.0 && s.temp_c > 0.0 {
                    c = lerp_rgb(c, DELTA_COLOR, s.delta * 0.75);
                }
                c = lerp_rgb(c, SALT_COLOR, s.salt * 0.92);

                // Sand seas
                c = lerp_rgb(c, [222, 180, 118], s.form.dune * 0.85);

                // Water leaves its marks: green threads in dry land, dark moist hollows elsewhere,
                // pale gravel along mountain streams.
                let stream = smoothstep(6.0, 12.0, s.log_flow) * (1.0 - s.form.dune) * smoothstep(0.03, 0.15, slope);
                if stream > 0.0 && s.temp_c > -3.0 {
                    let bed = if s.moisture < 0.30 {
                        [118, 122, 74]
                    } else if s.alpine > 0.5 && s.elev_m > 1500.0 {
                        [142, 138, 126]
                    } else {
                        [38, 82, 44]
                    };
                    c = lerp_rgb(c, bed, stream * 0.42);
                }

                let Lie { steep, hollow, .. } = *lie;
                let mantle = lie.mantle(s);
                // Beds only show in walls: lying ground is a mix of what crumbled there.
                let rock = rock_color(s, lie, lerp(150.0, steep * pixel_m, smoothstep(0.35, 0.9, steep)));
                // Thin soils show their rock.
                let thin = (1.0 - smoothstep(0.12, 0.50, s.moisture)).max(smoothstep(0.12, 0.40, slope) * 0.5) * (1.0 - s.form.dune) * (1.0 - s.flood);
                c = lerp_rgb(c, rock, 0.34 * thin);
                let bare = mantle.bare
                    .max(s.form.mesa * 0.35 * smoothstep(0.05, 0.25, slope))
                    .max(s.form.dome.max(s.form.hoodoo) * 0.85)
                    .max(s.form.dyke)
                    .max(s.form.cliff)
                    .max(s.form.badland * 0.8);
                // Fans of scree under the walls, and the rubble that glaciers left
                let streak = lie.patches.streak;
                c = lerp_rgb(c, mantle::scree_color(rock, streak), mantle.scree);
                let moraine = s.glacial * s.alpine * smoothstep(5.0, 1.0, s.temp_c) * smoothstep(0.0, -0.4, lie.lay.rise + 0.4 * lie.patches.ragged);
                c = lerp_rgb(c, [134, 129, 119], 0.7 * moraine);
                let mut p = Paint { ground: c, rock, bare, mantle };
                // Volcanoes: ash around the summit, dark tongues of lava, rust-colored cinders
                let v = &s.volcano;
                p = p.lerp([92, 84, 80], v.fresh * 0.85).lerp([48, 45, 46], v.flow * 0.80).lerp([122, 72, 54], v.cinder * 0.65);

                // Rocks washed by the waves, mud of sheltered shores
                let thawed = smoothstep(-9.0, -3.0, s.temp_c);
                if s.coast.strand > 0.0 {
                    let (ground, rock, firm) = strand_paint();
                    let t = s.coast.strand * thawed;
                    p = Paint { ground: lerp_rgb(p.ground, ground, t), rock: lerp_rgb(p.rock, rock, t * smoothstep(20.0, 4.0, s.coast.away_m)), bare: lerp(p.bare, firm * smoothstep(-0.35, 0.10, lie.patches.ragged + 0.4 * s.coast.crag), t), ..p };
                }
                // Behind the sand, pale grass holds dunes before any wood does.
                let dunes = s.beach.clear * (1.0 - s.beach.share) * s.coast.sand * (1.0 - s.coast.strand);
                if dunes > 0.0 {
                    let straw = lerp_rgb(lerp_rgb([150, 146, 104], [168, 158, 112], smoothstep(5.0, 22.0, s.temp_c)), beach::color(s), 0.30);
                    p = p.hide(straw, 0.62 * dunes * thawed * (0.8 + 1.2 * lie.patches.ragged).clamp(0.3, 1.0));
                }
                // Beaches, under the ice of the coldest coasts
                if s.beach.share > 0.0 {
                    p = p.hide(beach::color(s), s.beach.share * 0.96 * thawed);
                }

                // Less sky is seen from the bottom of a ravine than from a crest. Snow lights itself up.
                p = p.map(|c| scale_rgb(c, 1.0 - 0.55 * hollow.clamp(-0.28, 0.45)));
                return p.cover(lerp_rgb([244, 248, 253], [206, 222, 232], mantle.ice), mantle.snow);
            }
        }
        RenderLayer::Elevation => {
            if s.elev_m <= 0.0 {
                let d = (s.elev_m / -10_000.0).clamp(0.0, 1.0);
                lerp_rgb([82, 168, 202], [22, 14, 62], d.sqrt())
            } else {
                let e = (s.elev_m / 5500.0).clamp(0.0, 1.0);
                if e < 0.25 {
                    lerp_rgb([74, 146, 86], [198, 188, 116], e / 0.25)
                } else if e < 0.65 {
                    lerp_rgb([198, 188, 116], [156, 112, 80], (e - 0.25) / 0.40)
                } else {
                    lerp_rgb([156, 112, 80], [246, 248, 252], (e - 0.65) / 0.35)
                }
            }
        }
        RenderLayer::Biomes if s.elev_m <= 0.0 => {
            outline_coast(biome_color(sea_biome(s.elev_m, s.temp_c, sea_at(world, dir, s).reef)), coast)
        }
        RenderLayer::Cryosphere if s.elev_m <= 0.0 => {
            let sea = sea_at(world, dir, s);
            outline_coast(sea_ice_color(sea.coldest_c, sea.warmest_c), coast)
        }
        RenderLayer::Reefs if s.elev_m <= 0.0 => {
            let sea = sea_at(world, dir, s);
            reef_color(sea.suitable, sea.reef, sea.sediment_mg_l)
        }
        RenderLayer::Reefs => muted_land_color(s.elev_m),
        RenderLayer::Koppen | RenderLayer::Soils | RenderLayer::Vegetation if s.elev_m <= 0.0 => {
            outline_coast(PLAIN_SEA_COLOR, coast)
        }
        RenderLayer::Biomes | RenderLayer::Soils | RenderLayer::Vegetation if s.water_kind != 0 => {
            if s.water_kind == 2 { LAKE_COLOR } else { SALT_LAKE_COLOR }
        }
        RenderLayer::Koppen | RenderLayer::Biomes | RenderLayer::Soils | RenderLayer::Vegetation | RenderLayer::Cryosphere => {
            // `slope` is that of the shading: twice the real one, squeezed into [0, 1].
            let ground = surface_at(world, dir, s, 0.5 * slope / (1.0 - slope).max(1e-3));
            let c = match layer {
                RenderLayer::Koppen => koppen_color(ground.koppen),
                RenderLayer::Biomes => biome_color(ground.biome),
                RenderLayer::Soils => soil_color(ground.soil),
                RenderLayer::Vegetation => vegetation_color(&ground),
                _ => cryosphere_color(&ground),
            };
            outline_coast(c, coast)
        }
        RenderLayer::Winds => {
            let mut c = wind_speed_color(s.wind_speed_ms, s.elev_m > 0.0);
            // Crisp subtle coastline outline so continents stay readable under the wind field
            if coast {
                c = lerp_rgb(c, [240, 248, 255], 0.42);
            }
            c
        }
        RenderLayer::Pressure => {
            let mut c = pressure_color(s.pressure_hpa, s.elev_m > 0.0);
            // 4 hPa isobar contour lines (with emphasized 1012 hPa standard reference isobar)
            let iso_rem = s.pressure_hpa.rem_euclid(4.0);
            let dist_iso = iso_rem.min(4.0 - iso_rem);
            if dist_iso < 0.14 {
                let is_ref = (s.pressure_hpa - 1012.0).abs() < 0.35;
                let line_col = if is_ref { [255, 255, 255] } else { [20, 28, 42] };
                c = lerp_rgb(c, line_col, if is_ref { 0.85 } else { 0.55 });
            } else if coast {
                c = lerp_rgb(c, [18, 24, 36], 0.38);
            }
            c
        }
        RenderLayer::Plates => {
            // Plates are parted by one line; what happens inside fades from cell to cell.
            let p = wander(world, n_macro, dir, f32::INFINITY);
            let own = world.mesh.nearest_cell_from(p, s.nearest_cell);
            let plate = &world.tectonics.plate_id;
            let mut c = blend_cells(world, p, own, |i| plate[i] == plate[own], |i| cell_color(world, i, layer))
                .unwrap_or_else(|| cell_color(world, own, layer));
            // Subtle coastline contour so continents stay legible on the tectonic plate map
            if coast {
                c = lerp_rgb(c, [14, 20, 32], 0.42);
            }
            c
        }
        RenderLayer::Currents | RenderLayer::SeaSurface => {
            let mut c = if s.elev_m > 0.0 {
                muted_land_color(s.elev_m)
            } else {
                // Only sea cells count, so that coasts are not washed out by the land.
                let p = wander(world, n_macro, dir, f32::INFINITY);
                let near = world.mesh.nearest_cell_from(p, s.nearest_cell);
                let wts = world.mesh.smooth_weights(p, near);
                let sea = wts.iter().filter(|(i, _)| world.elevation.elevation_m[*i] <= 0.0);
                let (mut heat, mut speed, mut temp, mut sum) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                for &(i, w) in sea {
                    heat += world.ocean.heat_anomaly_c[i] * w;
                    speed += world.ocean.current[i].length() * w;
                    temp += world.climate.temperature_c[i] * w;
                    sum += w;
                }
                if sum < 1e-3 {
                    (heat, speed, temp, sum) = (0.0, 0.0, s.season_temp_c, 1.0);
                }
                if matches!(layer, RenderLayer::Currents) {
                    current_color(heat / sum, speed / sum)
                } else {
                    sst_color(temp / sum)
                }
            };
            if coast {
                c = lerp_rgb(c, [236, 244, 250], 0.35);
            }
            c
        }
        RenderLayer::Temperature => outline_coast(temperature_color(s.season_temp_c), coast),
        RenderLayer::Moisture => outline_coast(moisture_color(s.season_moisture, s.elev_m > 0.0), coast),
        RenderLayer::Geology => {
            let c = rock_map_color(s.rock.rock());
            let c = if s.elev_m <= 0.0 { lerp_rgb(c, PLAIN_SEA_COLOR, 0.62) } else { c };
            outline_coast(if s.water_kind != 0 { LAKE_COLOR } else { c }, coast)
        }
        RenderLayer::Hydrology if s.elev_m > 0.0 => {
            // Wavy divides instead of the hexagons of the mesh.
            let f = 1.2 / world.mesh.avg_edge_rad;
            let wave = |o: Vec3| n_macro.fbm(dir + o, 3, f, 2.0, 0.5);
            let shift = Vec3::new(
                wave(Vec3::new(1.3, 7.2, 4.8)),
                wave(Vec3::new(8.1, 2.6, 5.5)),
                wave(Vec3::new(3.9, 6.1, 9.7)),
            );
            let p = (dir + shift * (0.55 * world.mesh.avg_edge_rad)).normalize();
            let (_, wts) = world.mesh.sample_weights_from(p, s.nearest_cell);
            let land = wts.iter().filter(|(i, _)| world.elevation.elevation_m[*i] > 0.0);
            let mut c = land
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or([206, 200, 180], |&(i, _)| basin_color(world.rivers.basin[i]));
            c = lerp_rgb(c, GLACIAL_COLOR, 0.6 * smoothstep(0.2, 0.7, s.glacial));
            c = lerp_rgb(c, ALLUVIAL_COLOR, 0.85 * s.plain);
            c = lerp_rgb(c, DELTA_MAP_COLOR, s.delta);
            c = lerp_rgb(c, [255, 252, 246], s.salt);
            c = match s.water_kind {
                2 => LAKE_COLOR,
                3 => SALT_LAKE_COLOR,
                _ => lerp_rgb(c, river_order_color(s.order - CELL_ORDER), s.line),
            };
            outline_coast(c, coast)
        }
        RenderLayer::Hydrology => outline_coast(PLAIN_SEA_COLOR, coast),
        RenderLayer::Precipitation | RenderLayer::ThermalRange | RenderLayer::Erosion => {
            if s.elev_m <= 0.0 {
                return Paint::plain(outline_coast(PLAIN_SEA_COLOR, coast));
            }
            // Only land cells count, so that coasts stay sharp.
            let p = wander(world, n_macro, dir, f32::INFINITY);
            let near = world.mesh.nearest_cell_from(p, s.nearest_cell);
            let is_land = |i: usize| world.elevation.elevation_m[i] > 0.0;
            match blend_cells(world, p, near, is_land, |i| cell_color(world, i, layer)) {
                Some(c) => outline_coast(c, coast),
                None => muted_land_color(s.elev_m), // Islet too small for the simulation
            }
        }
    };
    Paint::plain(plain)
}

/// Lays beaches & raises sea cliffs on a grid of points `pixel_m` apart, `side` per row. A wall stands at a given
/// distance from the water, which only the slope of the coast tells: hence neighbors.
fn cut_cliffs(noise: &Noise3D, samples: &mut [SampledPoint], side: usize, pixel_m: f32, radius_m: f32, dir: &(dyn Fn(usize, usize) -> [f64; 3] + Sync)) {
    let rows = samples.len() / side;
    if side < 3 || rows < 3 || !samples.iter().any(|s| s.coast.above_m.abs() < 190.0) {
        return;
    }
    let above: Vec<f32> = samples.iter().map(|s| s.coast.above_m).collect();
    samples.par_chunks_exact_mut(side).enumerate().for_each(|(j, row)| {
        for (i, s) in row.iter_mut().enumerate() {
            cut_cliff(noise, s, &above, (i, j), (side, rows), pixel_m, radius_m, || dir(i, j));
        }
    });
}

/// The same at the point `(i, j)`. `above` holds the `Coast::above_m` of all.
#[allow(clippy::too_many_arguments)]
#[inline]
fn cut_cliff(noise: &Noise3D, s: &mut SampledPoint, above: &[f32], (i, j): (usize, usize), (side, rows): (usize, usize), pixel_m: f32, radius_m: f32, dir: impl Fn() -> [f64; 3]) {
    const SHORE_M: f32 = 400.0;
    let Coast { above_m, bold, top_m, beach_m, shingle, quiet, crag, .. } = s.coast;
    if above_m.abs() > 190.0 || (s.elev_m > 0.0) != (above_m > 0.0) || s.water_kind != 0 {
        return;
    }
    let at = |x: usize, y: usize| above[y * side + x];
    // Over 3 m on both sides: any closer, the slope would drown in the rounding of altitudes. Along the edge of
    // a tile, a parabola through the points of one side finds nearly the same as the neighbor does with its own.
    let step = ((3.0 / pixel_m).round() as usize).max(1);
    let slope = |k: usize, count: usize, h: &dyn Fn(usize) -> f32| {
        if k >= step && k + step < count {
            (h(k + step) - h(k - step)) / (2 * step) as f32
        } else if k + 2 * step < count {
            (4.0 * h(k + step) - 3.0 * h(k) - h(k + 2 * step)) / (2 * step) as f32
        } else if k >= 2 * step {
            (3.0 * h(k) - 4.0 * h(k - step) + h(k - 2 * step)) / (2 * step) as f32
        } else {
            let (a, b) = (k.saturating_sub(1), (k + 1).min(count - 1));
            (h(b) - h(a)) / (b - a) as f32
        }
    };
    let grade = slope(i, side, &|x| at(x, j)).hypot(slope(j, rows, &|y| at(i, y))) / pixel_m;
    // On a hump or in a hollow, the slope right there tells nothing.
    let mut away_m = above_m / grade.hypot(0.60 * s.coast.grade).max(1e-4);
    if above_m < 0.0 {
        // Folds of the ground would dig grooves in the bed: half of the distance comes from the usual slope.
        away_m = -(away_m * above_m / s.coast.grade.max(1e-4)).sqrt();
    }
    s.coast.away_m = away_m;
    // Buttresses & gullies, coves & headlands
    let d = dir();
    let wave = |len: f32, salt: f64| {
        let seen = smoothstep(1.5, 4.0, len / pixel_m);
        if seen > 0.0 { noise.fbm_fine(d.map(|c| c + salt), 1, f64::from(radius_m / len), 2.0, 0.5) * seen } else { 0.0 }
    };
    if above_m < 0.0 {
        let off_m = -away_m;
        if off_m < 1600.0 {
            // The bed goes down from the shoreline itself, over a bar or two of sand, or among rocks.
            let rocky = (1.0 - s.coast.sand) * smoothstep(0.35, 0.75, crag);
            let mut bed_m = beach::bed_m(off_m, rocky);
            let bar = |at: f32, wide: f32| { let x = (off_m - at * (1.0 + 0.7 * wave(410.0, 5.13))) / wide; (-x * x).exp() };
            if off_m < 400.0 {
                bed_m *= 1.0 - s.coast.sand * (0.34 * bar(62.0, 17.0) + 0.26 * bar(150.0, 38.0)) * (0.7 + 1.2 * wave(330.0, 6.41)).clamp(0.0, 1.2);
                let reef = wave(34.0, 7.77) + 0.6 * wave(13.0, 8.83);
                bed_m -= rocky * reef * (0.40 * bed_m).min(0.9) * smoothstep(260.0, 60.0, off_m);
            }
            s.elev_m = -lerp(bed_m, -s.elev_m, smoothstep(120.0, 1600.0, off_m)).max(0.01);
        }
        // Further out the same sand covers all: what lies on the shore draws no line across the bed.
        let out = smoothstep(40.0, 450.0, off_m);
        s.coast.sand = lerp(s.coast.sand, 0.85, out);
        s.coast.mud *= 1.0 - out;
        s.coast.strand = 1.0;
        s.beach = Beach { shingle, wet: smoothstep(14.0, 6.0, pixel_m), ..Beach::default() };
        return;
    }
    // Whatever the hills behind, land rises gently from the water, and from its very level.
    let gentle = 0.12 * away_m;
    if away_m < SHORE_M && s.elev_m > gentle {
        s.elev_m = lerp(gentle, s.elev_m, smoothstep(0.35 * SHORE_M, SHORE_M, away_m)).max(0.01);
    }
    // Waves & spray keep plants off the rocks, further up on headlands.
    if away_m < 90.0 + pixel_m {
        let width_m = lerp(5.0, 26.0, crag.max(bold)) * (1.0 + 1.1 * wave(47.0, 3.71) + 0.9 * wave(12.0, 4.93));
        s.coast.strand = smoothstep(1.5 * width_m, 0.5 * width_m, away_m) * smoothstep(120.0, 30.0, pixel_m) * quiet;
        s.beach.clear = s.coast.strand;
    }
    if beach_m > 5.0 && away_m < 1.6 * beach_m + 60.0 + pixel_m {
        // Its inner edge winds, with blowouts & tongues of grass.
        let width_m = beach_m * (1.0 + 0.5 * wave(230.0, 3.19)) + 16.0 * wave(61.0, 4.27) + 9.0 * wave(23.0, 5.81) + 5.0 * wave(8.0, 6.67);
        let strand = s.coast.strand;
        s.beach = beach::at(away_m, width_m, shingle, pixel_m);
        s.beach.clear = s.beach.clear.max(strand);
        // The ground behind comes down to it over a few steps.
        let hold = smoothstep(width_m + 28.0, width_m, away_m) * smoothstep(5.0, 13.0, width_m) * quiet;
        let strand_m = beach::profile_m(away_m, shingle).min(30.0 * above_m);
        let shift = (strand_m - s.elev_m) * hold;
        s.elev_m += shift;
        s.rock.depth_m -= shift;
        s.micro.stone *= 1.0 - s.beach.share;
        s.micro.tint *= 1.0 - 0.75 * s.beach.share;
        if s.beach.share > 0.5 && s.rock.cover != Some(Rock::Reef) {
            s.rock.cover = Some(if shingle > 0.5 { Rock::Alluvium } else { Rock::Sand });
        }
    }
    if bold <= 0.0 {
        return;
    }
    // Only the boldest coasts end in a wall; the others come down in a steep hillside.
    let width_m = lerp(2.4, 0.90, bold) * top_m + 12.0;
    // A strand always parts the wall from the water, & fallen rock piles up behind it.
    // On flat shores the distance to the water is unsure: there, only the ground itself tells how
    // high the land may stand, or pools would open at the bottom of pits.
    let strand_m = (0.10 * away_m + 1.15 * (away_m - 22.0).max(0.0)).min(20.0 * above_m);
    if away_m < 4.0 * width_m + 80.0 {
        // Hollows of the foot do not reach the top: no gully runs straight down the wall.
        let high = (s.elev_m.max(away_m / width_m * top_m) / top_m).clamp(0.0, 1.0);
        away_m += 75.0 * wave(260.0, 0.71) + 22.0 * lerp(wave(83.0, 1.13), wave(71.0, 2.37), high);
    }
    let t = (away_m - 26.0) / width_m;
    // Steep from foot to edge, with an apron of fallen rock & a worn lip
    let mut rise = 0.10 * smoothstep(-0.25, 0.10, t) + 0.90 * smoothstep(0.02, 0.98, t);
    let wall = smoothstep(-0.15, 0.05, t) * (1.0 - smoothstep(0.95, 1.12, t));
    // Harder beds jut out as ledges.
    let ledge = s.rock.bedding() * wall * smoothstep(3.0, 1.2, pixel_m / 3.0);
    if ledge > 0.0 {
        let bed = rise * top_m / 11.0;
        let step = (bed.floor() + smoothstep(0.30, 0.75, bed - bed.floor())) * 11.0 / top_m;
        rise += (step - rise) * 0.40 * ledge;
    }
    let lift = ((top_m * rise).min(strand_m) - s.elev_m).max(0.0) * smoothstep(0.0, 0.35, bold);
    s.form.cliff = s.form.cliff.max(wall * smoothstep(0.25, 0.6, bold));
    s.beach.share *= 1.0 - s.form.cliff;
    s.elev_m += lift;
    s.rock.depth_m -= lift;
}

/// Ground of a tile with one more pixel all around, `TILE_TEX_RES + 2` per row.
fn sample_tile(world: &WorldSnapshot, terrain: &Terrain, noises: &Noises, face: u8, level: u8, tx: u32, ty: u32) -> Vec<SampledPoint> {
    // Evaluate a (TILE_TEX_RES + 2) x (TILE_TEX_RES + 2) grid so finite-difference
    // hillshading has zero seam across tile borders!
    let pad_res = TILE_TEX_RES + 2;
    let mut samples = SAMPLE_GRIDS.lock().unwrap().pop().unwrap_or_default();
    // Every point is overwritten below.
    samples.resize(
        pad_res * pad_res,
        SampledPoint::default(),
    );

    let pixel_step = 2.0 / (1u32 << level) as f32 / (TILE_TEX_RES - 1) as f32;
    let span = TILE_TEX_RES as i32 - 1;
    let (px0, py0) = (tx as i32 * span - 1, ty as i32 * span - 1);
    let radius_m = world.params.planet.radius_km * 1000.0;
    let pixel_m = pixel_step * 0.7854 * radius_m;
    let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| {
        ground_square(world, terrain, noises, face, level, x0, y0, side)
    };
    prepare_rills(world, terrain, noises, face, level, px0, py0, pad_res);
    let eroded = terrain.sample(face, level, px0, py0, pad_res, radius_m, &ground);
    let grid = CoarseGrid::new(world, noises, face, level, px0, py0, pad_res);

    samples
        .par_chunks_exact_mut(pad_res)
        .enumerate()
        .for_each(|(j, row)| {
            let y = py0 + j as i32;
            let line = grid.line(y);
            let mut hint = world.mesh.nearest_cell(pixel_dir(face, level, px0, y));
            for (i, out) in row.iter_mut().enumerate() {
                let x = px0 + i as i32;
                let c = grid.node(&line, x);
                hint = world.mesh.nearest_cell_from(pixel_dir(face, level, x, y), hint);
                *out = sample_at(world, terrain, noises, &grid.flags, &eroded, face, level, (x, y), (i, j), &c, hint, pixel_m);
            }
        });
    cut_cliffs(&noises.micro, &mut samples, pad_res, pixel_m, radius_m, &|x, y| fine_pixel_dir(face, level, px0 + x as i32, py0 + y as i32));
    samples
}

/// Point `(x, y)` of a face, at `(i, j)` in the grid of a tile whose relief is `eroded`.
#[allow(clippy::too_many_arguments)]
#[inline]
fn sample_at(world: &WorldSnapshot, terrain: &Terrain, noises: &Noises, flags: &CoarseFlags, eroded: &[Eroded], face: u8, level: u8, (x, y): (i32, i32), (i, j): (usize, usize), c: &CoarseNode, hint: usize, pixel_m: f32) -> SampledPoint {
    let pad_res = TILE_TEX_RES + 2;
    let dir = pixel_dir(face, level, x, y);
    let at = j * pad_res + i;
    // Steepness of the eroded relief; the outer pixels take that of their neighbor.
    let (i1, j1) = (i.clamp(1, pad_res - 2), j.clamp(1, pad_res - 2));
    let near = |dx: usize, dy: usize| eroded[(j1 + dy - 1) * pad_res + i1 + dx - 1].relief_m;
    let slope = (near(2, 1) - near(0, 1)).hypot(near(1, 2) - near(1, 0)) / (2.0 * pixel_m);
    evaluate_point_fast(
        world, terrain, dir, c, hint, level, flags, noises, eroded[at], slope,
        fine_pixel_dir(face, level, x, y), true,
    )
}

/// Relief around a tile as woods see it, if there is any land.
#[allow(clippy::too_many_arguments)]
fn land_around(
    world: &WorldSnapshot,
    terrain: &Terrain,
    noises: &Noises,
    samples: &[SampledPoint],
    face: u8,
    level: u8,
    (px0, py0): (i32, i32),
    pixel_m: f32,
) -> Option<Land> {
    if pixel_m >= RELIEF_SEEN_M || samples.iter().all(|s| s.elev_m <= 0.0) {
        return None;
    }
    let w = Window::of_tile(level, FIRST_LEVEL, px0, py0, pixel_m)?;
    let radius_m = world.params.planet.radius_km * 1000.0;
    let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| ground_square(world, terrain, noises, face, level, x0, y0, side);
    let relief = terrain.sample(face, w.level, w.x0, w.y0, w.side, radius_m, &ground);
    let base = ground_parts(world, terrain, noises, face, w.level, w.x0, w.y0, w.side, false);
    let heights: Vec<f32> = relief.iter().zip(&base).map(|(r, b)| (r.relief_m + b.base_m).max(0.0)).collect();
    crate::terrain::recycle_ground(base);
    Some(Land::new(&w, level, &heights, pixel_m * (1u32 << (level - w.level)) as f32, |x, y| pixel_dir(face, w.level, x, y)))
}

/// What the climate lets grow at a point, and the wind there.
fn plants_climate(world: &WorldSnapshot, dir: Vec3, s: &SampledPoint) -> (Surface, Vec3) {
    let around = world.mesh.smooth_weights(dir, s.nearest_cell);
    let wind = around.iter().fold(Vec3::ZERO, |sum, &(i, w)| sum + world.atmo_ocean.wind_vec[i] * w);
    // Beaches are much finer than the nodes: `CoverGrid::at` clears them.
    (settle(surface_site(world, dir, s, 0.0).surface(), s), wind)
}

/// Displacement & altitude of the reference level of the beds (m) at the vertex `(mx, my)` of the mesh. Vertices fall
/// between pixels, but for those on the sides of the tile, which are those of its neighbors.
fn mesh_point(samples: &[SampledPoint], (mx, my): (usize, usize), layer: RenderLayer) -> [f32; 2] {
    const LAST: usize = TILE_MESH_RES - 1;
    let along = |m: usize| (m * (TILE_TEX_RES - 1) / LAST, (m * (TILE_TEX_RES - 1) % LAST) as f32 / LAST as f32);
    let ((x, fx), (y, fy)) = (along(mx), along(my));
    let mut out = [0.0f32; 2];
    for (dx, dy, w) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
        if w > 0.0 {
            let s = &samples[(y + dy + 1) * (TILE_TEX_RES + 2) + x + dx + 1];
            out[0] += w * mesh_disp(s, layer);
            out[1] += w * (s.elev_m.max(0.0) + s.rock.depth_m);
        }
    }
    out
}

/// Displacement of the mesh at a point.
fn mesh_disp(s: &SampledPoint, layer: RenderLayer) -> f32 {
    let h = s.elev_m;
    if h <= 0.0 {
        if layer.shows_sea_floor() {
            // Same scale as the mountains, downwards. Sea ice floats at the surface.
            let ice = if matches!(layer, RenderLayer::Physical) {
                sea_ice_cover(s.season_temp_c)
            } else {
                0.0
            };
            -(-h / 8000.0).min(1.4) * DISPLAY_8KM * (1.0 - ice)
        } else {
            0.0
        }
    } else {
        // In proportion to the altitude: anything else would stretch banks & shores more than mountains.
        // Without a ceiling, which would draw every summit above it as a flat table.
        h / 8000.0 * DISPLAY_8KM
    }
}

/// Altitude of dry land at a point `(x, y)` of a face, as `sample_at`, for the relief seen around a tile.
#[allow(clippy::too_many_arguments)]
#[inline]
fn outlook_at(world: &WorldSnapshot, terrain: &Terrain, noises: &Noises, flags: &CoarseFlags, face: u8, level: u8, (x, y): (i32, i32), c: &CoarseNode, hint: usize, pixel_m: f32, eroded: impl Fn(i32, i32) -> Eroded) -> f32 {
    let near = |dx: i32, dy: i32| eroded(x + dx, y + dy).relief_m;
    let slope = (near(1, 0) - near(-1, 0)).hypot(near(0, 1) - near(0, -1)) / (2.0 * pixel_m);
    let s = evaluate_point_fast(world, terrain, pixel_dir(face, level, x, y), c, hint, level, flags, noises, eroded(x, y), slope, fine_pixel_dir(face, level, x, y), true);
    // `cut_cliff` brings the shore down to the water: left as it is here, it would cast a shadow on it.
    let away_m = s.coast.above_m.max(0.0) / s.coast.grade.max(1e-4);
    if away_m < 120.0 { s.elev_m.max(0.0).min(0.04 * away_m) } else { s.elev_m.max(0.0) }
}

/// Altitudes of a window around a tile.
fn outlook(world: &WorldSnapshot, terrain: &Terrain, noises: &Noises, face: u8, w: &light::Window, radius_m: f32) -> Vec<f32> {
    let (level, side) = (w.level as u8, w.side as usize);
    let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| ground_square(world, terrain, noises, face, level, x0, y0, side);
    let eroded = terrain.sample(face, level, w.x0 - 1, w.y0 - 1, side + 2, radius_m, &ground);
    let mut grid = CoarseGrid::new(world, noises, face, level, w.x0, w.y0, side);
    // They only cut a few meters.
    grid.flags.rills = false;
    let mut out = vec![0.0f32; side * side];
    out.par_chunks_exact_mut(side).enumerate().for_each(|(j, row)| {
        for (i, out) in row.iter_mut().enumerate() {
            let (x, y) = (w.x0 + i as i32, w.y0 + j as i32);
            let (c, near) = grid.at(x, y);
            let hint = world.mesh.nearest_cell_from(pixel_dir(face, level, x, y), near);
            *out = outlook_at(world, terrain, noises, &grid.flags, face, level, (x, y), &c, hint, grid.flags.pixel_rad * radius_m, |x, y| eroded[(y - w.y0 + 1) as usize * (side + 2) + (x - w.x0 + 1) as usize]);
        }
    });
    out
}

/// Light on a pixel of a tile, from its neighbors & the relief around.
unsafe fn light_at(heights: &Heights, samples: &[SampledPoint], canvas: &Canvas, (px, py): (usize, usize), pixel_m: f32, radius_m: f32) -> [u8; light::BYTES] {
    let span = TILE_TEX_RES as i32 - 1;
    // As in `mesh_disp`: sea ice floats at the surface.
    let drawn = |x: usize, y: usize| {
        let s = &samples[y * (TILE_TEX_RES + 2) + x];
        if s.elev_m > 0.0 { s.elev_m } else { s.elev_m * (1.0 - sea_ice_cover(s.season_temp_c)) }
    };
    let (x, y, run) = (px + 1, py + 1, 2.0 * pixel_m);
    let slope = ((drawn(x + 1, y) - drawn(x - 1, y)) / run, (drawn(x, y + 1) - drawn(x, y - 1)) / run);
    let last = TILE_TEX_RES as i32 + 1;
    let close = |dx: i32, dy: i32| samples[(y as i32 + dy).clamp(0, last) as usize * (TILE_TEX_RES + 2) + (x as i32 + dx).clamp(0, last) as usize].elev_m.max(0.0);
    heights.light_at(canvas.face, canvas.level, (canvas.tx as i32 * span + px as i32, canvas.ty as i32 * span + py as i32), slope, radius_m, close)
}

/// All that the pixels of a tile are painted from.
#[repr(C)]
struct Canvas<'a> {
    world: &'a WorldSnapshot,
    noises: &'a Noises,
    samples: &'a [SampledPoint],
    cover: Option<&'a flora::CoverGrid>,
    layer: RenderLayer,
    face: u8,
    level: u8,
    tx: u32,
    ty: u32,
}

/// One pixel of a tile.
#[derive(Clone, Copy, Default)]
struct Pixel {
    ground: [u8; 3],
    rock: [u8; 4],
    kind: u8,
    space: [u8; 3],
    shore: [u8; SHORE_BYTES],
}

impl Canvas<'_> {
    fn pixel(&self, px: usize, py: usize) -> Pixel {
        let Self { world, noises, samples, cover, layer, face, level, tx, ty } = *self;
        let mut out = Pixel::default();
        let pad_res = TILE_TEX_RES + 2;
        let n_macro = &noises.macro_;
        let step_f64 = 2.0 / f64::from(1u32 << level);
        let (step, u0, v0) = (step_f64 as f32, (-1.0 + f64::from(tx) * step_f64) as f32, (-1.0 + f64::from(ty) * step_f64) as f32);
        let pixel_step = step / (TILE_TEX_RES - 1) as f32;
        let span = TILE_TEX_RES as i32 - 1;
        let (px0, py0) = (tx as i32 * span - 1, ty as i32 * span - 1);
        let radius_m = world.params.planet.radius_km * 1000.0;
        let pixel_m = pixel_step * 0.7854 * radius_m;
        // Approximate physical meters per texture pixel at this LoD level for true slope shading.
        let arc_rad = step * 0.7854 / (TILE_TEX_RES - 1) as f32;
        let dx_m = (arc_rad * world.params.planet.radius_km * 1000.0).max(0.5);
        let physical = matches!(layer, RenderLayer::Physical);
        let from_space = physical && level <= satellite::LAST_LEVEL;
        let nyquist = 0.4 * radius_m / pixel_m;
        let shaded_layer = matches!(layer, RenderLayer::Physical | RenderLayer::Elevation | RenderLayer::Geology);
        let surface_layer = matches!(
            layer,
            RenderLayer::Koppen | RenderLayer::Biomes | RenderLayer::Soils | RenderLayer::Vegetation | RenderLayer::Cryosphere | RenderLayer::Reefs
        );
        let reach = ((14.0 / dx_m).round() as usize).clamp(1, 24);
        let sy = py + 1;
        let sx = px + 1;
        let s = &samples[sy * pad_res + sx];

        let (slope, shade) = if (shaded_layer || surface_layer) && s.elev_m > 0.0 && s.water_kind == 0 {
            let hl = samples[sy * pad_res + (sx - 1)].elev_m.max(0.0);
            let hr = samples[sy * pad_res + (sx + 1)].elev_m.max(0.0);
            let hd = samples[(sy - 1) * pad_res + sx].elev_m.max(0.0);
            let hu = samples[(sy + 1) * pad_res + sx].elev_m.max(0.0);

            // Level-independent physical slope & hillshading -> ZERO rectangular tile brightness seams!
            let z_exag = 2.0;
            let dz_dx = ((hr - hl) / (2.0 * dx_m)) * z_exag;
            let dz_dy = ((hu - hd) / (2.0 * dx_m)) * z_exag;
            let grad_mag = (dz_dx * dz_dx + dz_dy * dz_dy).sqrt();
            // A step of a single pixel is a seam of the relief, not a cliff: walls go on over 14 m.
            let grad_wide = if reach > 1 {
                let (x0, x1) = (sx.saturating_sub(reach), (sx + reach).min(pad_res - 1));
                let (y0, y1) = (sy.saturating_sub(reach), (sy + reach).min(pad_res - 1));
                let h = |x: usize, y: usize| samples[y * pad_res + x].elev_m.max(0.0);
                ((h(x1, sy) - h(x0, sy)) / (x1 - x0) as f32).hypot((h(sx, y1) - h(sx, y0)) / (y1 - y0) as f32) / dx_m * z_exag
            } else {
                grad_mag
            };
            let steep = grad_mag.min(1.5 * grad_wide);
            let slope = (steep / (1.0 + steep)).clamp(0.0, 1.0);

            // Directional NW sunlight in tangent space with crisp canyon crevices
            let nx = -dz_dx;
            let ny = -dz_dy;
            let nz = 1.0;
            let inv_n = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
            let dot = (nx * -0.62 + ny * 0.56 + nz * 0.55) * inv_n;
            let shade = (0.58 + 0.72 * dot.clamp(0.0, 1.0)).clamp(0.58, 1.28);
            (slope, shade)
        } else if shaded_layer && s.elev_m <= 0.0 {
            // Level-independent bathymetric hillshading -> ZERO ocean tile seams!
            let hl = samples[sy * pad_res + (sx - 1)].elev_m.min(0.0);
            let hr = samples[sy * pad_res + (sx + 1)].elev_m.min(0.0);
            let hd = samples[(sy - 1) * pad_res + sx].elev_m.min(0.0);
            let hu = samples[(sy + 1) * pad_res + sx].elev_m.min(0.0);
            let z_exag = 3.6;
            let dz_dx = ((hr - hl) / (2.0 * dx_m)) * z_exag;
            let dz_dy = ((hu - hd) / (2.0 * dx_m)) * z_exag;
            let grad_mag = (dz_dx * dz_dx + dz_dy * dz_dy).sqrt();
            let sea_slope = (grad_mag / (1.0 + grad_mag)).clamp(0.0, 1.0);

            let nx = -dz_dx;
            let ny = -dz_dy;
            let nz = 1.0;
            let inv_n = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
            let dot = (nx * -0.62 + ny * 0.56 + nz * 0.55) * inv_n;
            let shade = (0.58 + 0.68 * dot.clamp(0.0, 1.0)).clamp(0.56, 1.26);
            (sea_slope, shade)
        } else {
            (0.0, 1.0)
        };

        let dir = if matches!(
            layer,
            RenderLayer::Plates
                | RenderLayer::Currents
                | RenderLayer::SeaSurface
                | RenderLayer::Precipitation
                | RenderLayer::ThermalRange
                | RenderLayer::Erosion
                | RenderLayer::Hydrology
        ) || surface_layer
            || (matches!(layer, RenderLayer::Physical) && s.elev_m <= 0.0 && reef_light(-s.elev_m) > 0.0)
        {
            cube_to_sphere(
                face,
                u0 + px as f32 * pixel_step,
                v0 + py as f32 * pixel_step,
            )
        } else {
            Vec3::Y
        };
        let hollow = if shaded_layer && s.elev_m > 0.0 && s.water_kind == 0 {
            let h = |x: usize, y: usize| samples[y * pad_res + x].elev_m.max(0.0);
            (h(sx - 1, sy) + h(sx + 1, sy) + h(sx, sy - 1) + h(sx, sy + 1) - 4.0 * s.elev_m) / dx_m
        } else {
            0.0
        };
        // On walls, light & grain belong to the shader: from above, they would be stretched downwards.
        let steep = if s.elev_m > 0.0 { 0.5 * slope / (1.0 - slope).max(1e-3) } else { 0.0 };
        let wall = s.form.cliff.max(smoothstep(0.8, 1.5, steep));
        let (shade, hollow) = (lerp(shade, 0.92, wall), hollow * (1.0 - wall));
        let dry = s.elev_m > 0.0;
        let coast = [(sx - 1, sy), (sx + 1, sy), (sx, sy - 1), (sx, sy + 1)]
            .iter()
            .any(|&(x, y)| (samples[y * pad_res + x].elev_m > 0.0) != dry);
        let plants = cover.map(|c| c.at(px, py, s));
        let mut lie = Lie { steep: Lie::true_slope(steep, pixel_m), hollow, lay: plants.map_or(Default::default(), |p| p.lay()), patches: Patches::default() };
        if physical && (s.elev_m > 0.0 || s.coast.strand > 0.0) && s.water_kind == 0 {
            lie.patches = Patches::new(&noises.valley, fine_pixel_dir(face, level, px0 + sx as i32, py0 + sy as i32), radius_m, nyquist);
        }
        let mut c = color_for_sample(world, n_macro, dir, s, layer, slope, (plants, pixel_m), &lie, coast);
        if physical {
            let beds = Exposure { depth_m: s.rock.depth_m + lie.patches.stray_m(), ..s.rock };
            out.kind = if s.rock.massive > 0.5 && s.rock.cover.is_none() {
                KARST_KIND
            } else if c.mantle.scree > 0.5 {
                Rock::Till as u8
            } else {
                beds.main_rock(lerp(150.0, 1.0, smoothstep(0.35, 0.9, steep))) as u8
            };
        }
        if from_space {
            let water = if s.elev_m <= 0.0 && s.elev_m > -400.0 {
                sea_at(world, cube_to_sphere(face, u0 + px as f32 * pixel_step, v0 + py as f32 * pixel_step), s)
            } else {
                SeaPoint::default()
            };
            let view = satellite::View {
                shade,
                slope,
                hollow,
                rock: c.rock,
                mantle: Mantle { bare: c.bare / (1.0 - c.mantle.snow).max(1e-3), ..c.mantle },
                mud_mg_l: water.sediment_mg_l,
                reef: water.reef,
                sea_ice: if s.elev_m <= 0.0 { sea_ice_cover(s.season_temp_c) } else { 0.0 },
                nyquist,
                woods: plants.map_or(Default::default(), |p| p.from_space()),
            };
            out.space = satellite::color(&noises.valley, fine_pixel_dir(face, level, px0 + sx as i32, py0 + sy as i32), s, &view);
        }
        // The browser lights the land of the physical map, see `light`.
        // So does it with the shallows: shaded here, they would stand out from the beach along the waterline.
        let shade = if physical { if dry { 1.0 } else { lerp(1.0, shade, smoothstep(0.5, 9.0, -s.elev_m)) } } else { shade };
        if shaded_layer {
            let ice = if matches!(layer, RenderLayer::Physical) && s.elev_m <= 0.0 {
                sea_ice_cover(s.season_temp_c)
            } else {
                0.0
            };
            // The light of the sky fills the shade of snow.
            let snow = 0.6 * c.mantle.snow;
            c.rock = scale_rgb(c.rock, shade);
            // Ice hides the rocks of the shallows.
            c.bare *= 1.0 - ice;
            c.ground = lerp_rgb(scale_rgb(c.ground, lerp(lerp(shade, 1.0, ice), 0.98, snow)), SEA_ICE_COLOR, ice);
        }
        // Subtle high-frequency surface micro-grain (canopy, rock, soil, seabed, reefs) at all zoom levels
        if matches!(layer, RenderLayer::Physical) {
            // Large lowland rivers are laden with silt; braids run over pale gravel.
            c = c.hide([164, 156, 140], s.gravel * 0.75);
            let snowy = c.flat()[2] as i32 > 200;
            if !snowy && s.elev_m > 0.0 {
                c = c.map(|c| scale_rgb(c, 1.0 + 0.22 * s.micro.tint * (1.0 - wall)));
                c.bare = 1.0 - (1.0 - c.bare) * (1.0 - s.micro.stone * 0.75 * (1.0 - wall));
                c = c.hide(scale_rgb([158, 146, 122], shade), s.bed.strand * 0.80);
            }
            let mut water = lerp_rgb(RIVER_COLOR, [92, 104, 88], s.plain * 0.55);
            // Around the mouth, both waters mix: the same colors on both sides of the shoreline.
            if s.elev_m <= 0.0 {
                c = c.hide(water, s.fresh);
            }
            if s.bed.depth_m > 0.0 {
                // The bed shows through shallow water.
                let clear = (-s.bed.depth_m / 0.9).exp() * 0.75;
                water = lerp_rgb(water, scale_rgb([128, 126, 98], 0.85 + 0.3 * s.micro.tint), clear);
                water = lerp_rgb(water, [206, 222, 228], s.bed.foam * 0.6);
                water = lerp_rgb(water, [122, 118, 110], s.bed.stone * 0.9);
            }
            water = lerp_rgb(sea_floor_color(-2.0), water, s.fresh);
            c = c.hide(water, s.river);
            let h = ((px as u32).wrapping_mul(374761393) ^ (py as u32).wrapping_mul(668265263) ^ (tx.wrapping_mul(2246822519)) ^ (ty.wrapping_mul(3266489917)))
                .wrapping_mul(1274126177);
            let amp = if s.elev_m > 0.0 { 0.07 } else { 0.055 };
            let grain = (((h >> 24) as f32) / 255.0 - 0.5) * amp;
            c = c.map(|c| scale_rgb(c, 1.0 + grain));
        }
        if physical {
            out.rock = [c.rock[0], c.rock[1], c.rock[2], (c.bare.clamp(0.0, 1.0) * 255.0) as u8];
            out.shore = shore_bytes(s);
        }
        out.ground = c.ground;
        out
    }
}

/// Where the water of a pixel lies: how much of it is under a lake or a river & how deep (up to 16 m, finer near the
/// surface), how far the sea is (128 on the shoreline, more at sea) and how sandy its shore is. At sea, the first one
/// is the share of river water; in a river, the last one is that of sea water.
fn shore_bytes(s: &SampledPoint) -> [u8; SHORE_BYTES] {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let (mut fresh, mut depth_m) = (0.0f32, 0.0f32);
    if s.elev_m > 0.0 {
        fresh = s.river;
        depth_m = s.bed.depth_m.max(0.15) * smoothstep(0.0, 0.6, s.river);
        if s.water_kind != 0 {
            let ice = if s.water_kind == 3 { smoothstep(0.5, -4.0, s.temp_c) } else { 0.0 };
            (fresh, depth_m) = (1.0 - ice, 0.10 + 14.0 * s.lake_depth);
        }
    }
    let mut beside = s.coast.sand.max(0.6 * s.coast.mud);
    if s.elev_m > 0.0 {
        // Under water no sand shows: the last byte tells how salty it is.
        beside = lerp(beside, if s.water_kind != 0 { 0.0 } else { 1.0 - s.fresh }, smoothstep(0.2, 0.6, fresh));
    } else if s.fresh > 0.0 {
        fresh = s.fresh;
        // Depth of the river, as in `micro::river_bed`
        depth_m = 0.27 * (1132.0 * s.river_size).powf(0.6) * smoothstep(0.0, 0.5, s.fresh);
    }
    let far = (s.coast.away_m.abs() / SHORE_REACH_M).min(1.0).sqrt().copysign(-s.coast.away_m);
    [byte(fresh), byte((depth_m / 16.0).max(0.0).sqrt()), byte(0.5 + 0.5 * far), byte(beside)]
}

/// Renders a single Cube-Sphere Quadtree LoD tile into a compact binary payload:
/// - `[TILE_MESH_RES * TILE_MESH_RES]` f32 normalized displacement heights (little-endian)
/// - `[TILE_TEX_RES * TILE_TEX_RES * 3]` u8 RGB texture with per-pixel hillshading
/// - `[4]` f32 bedding of the rocks at the corners
/// - `[TILE_MESH_RES * TILE_MESH_RES]` f32 altitudes of the reference level of the beds (m)
/// - on the physical layer, `[ROCK_TEX_RES * ROCK_TEX_RES * 4]` u8 color of the bare rock & how much of it shows;
///   the RGB texture then only holds what covers it
/// - on the physical layer, `[TILE_TEX_RES * TILE_TEX_RES]` u8 kind of rock: its place in `Rock::ALL`, or `KARST_KIND`
/// - on the physical layer, `[TILE_TEX_RES * TILE_TEX_RES * light::BYTES]` u8 slopes, shadows & sky, see `light`
/// - on the physical layer up to `satellite::LAST_LEVEL`, `[TILE_TEX_RES * TILE_TEX_RES * 3]` u8 RGB seen from space
/// - on the physical layer, `[TILE_TEX_RES * TILE_TEX_RES * SHORE_BYTES]` u8 water & shores, see `shore_bytes`
/// - on some levels, the plants & stones of `flora::scatter`
pub fn render_lod_tile_binary(
    world: &WorldSnapshot,
    terrain: &Terrain,
    face: u8,
    level: u8,
    tx: u32,
    ty: u32,
    layer: RenderLayer,
) -> Vec<u8> {
    let face = face.min(5);
    let level = level.min(17);
    let n_tiles = 1u32 << level;
    let tx = tx.min(n_tiles - 1);
    let ty = ty.min(n_tiles - 1);

    let step_f64 = 2.0 / n_tiles as f64;
    let step = step_f64 as f32;

    let noises = Noises::new(world);

    let pad_res = TILE_TEX_RES + 2;
    let samples = sample_tile(world, terrain, &noises, face, level, tx, ty);
    let pixel_step = step / (TILE_TEX_RES - 1) as f32;
    let span = TILE_TEX_RES as i32 - 1;
    let (px0, py0) = (tx as i32 * span - 1, ty as i32 * span - 1);
    let radius_m = world.params.planet.radius_km * 1000.0;
    let pixel_m = pixel_step * 0.7854 * radius_m;

    // 1. Heights of the vertices, and of the reference level of the beds there: these are drawn parallel to it.
    let (heights, tops): (Vec<f32>, Vec<f32>) =
        (0..TILE_MESH_RES * TILE_MESH_RES).map(|k| mesh_point(&samples, (k % TILE_MESH_RES, k / TILE_MESH_RES), layer).into()).unzip();

    // 2. Build RGB texture with crisp high-contrast per-pixel hillshading & bathymetric relief.
    let mut rgb = vec![0u8; TILE_TEX_RES * TILE_TEX_RES * 3];
    let mut rocks = vec![[0u8; 4]; if matches!(layer, RenderLayer::Physical) { TILE_TEX_RES * TILE_TEX_RES } else { 0 }];
    // Which rock lies at each pixel, and the ground as a satellite sees it
    let physical = matches!(layer, RenderLayer::Physical);
    let mut kinds = vec![0u8; if physical { TILE_TEX_RES * TILE_TEX_RES } else { 0 }];
    let from_space = physical && level <= satellite::LAST_LEVEL;
    let mut space = vec![0u8; if from_space { TILE_TEX_RES * TILE_TEX_RES * 3 } else { 0 }];
    let mut shores = vec![[0u8; SHORE_BYTES]; kinds.len()];

    let cover = matches!(layer, RenderLayer::Physical).then(|| {
        let land = land_around(world, terrain, &noises, &samples, face, level, (px0, py0), pixel_m);
        let dir = |x: usize, y: usize| fine_pixel_dir(face, level, px0 + x as i32, py0 + y as i32);
        flora::CoverGrid::new(&noises.valley, &samples, pad_res, (px0, py0), land, &dir, (radius_m, pixel_m), |x, y, s| {
            plants_climate(world, pixel_dir(face, level, px0 + x as i32, py0 + y as i32), s)
        })
    });
    let canvas = Canvas { world, noises: &noises, samples: &samples, cover: cover.as_ref(), layer, face, level, tx, ty };
    let mut rock_rows: Vec<&mut [[u8; 4]]> = rocks.chunks_exact_mut(TILE_TEX_RES).collect();
    rock_rows.resize_with(TILE_TEX_RES, Default::default);
    let mut kind_rows: Vec<&mut [u8]> = kinds.chunks_exact_mut(TILE_TEX_RES).collect();
    kind_rows.resize_with(TILE_TEX_RES, Default::default);
    let mut space_rows: Vec<&mut [u8]> = space.chunks_exact_mut(TILE_TEX_RES * 3).collect();
    space_rows.resize_with(TILE_TEX_RES, Default::default);
    let mut shore_rows: Vec<&mut [[u8; SHORE_BYTES]]> = shores.chunks_exact_mut(TILE_TEX_RES).collect();
    shore_rows.resize_with(TILE_TEX_RES, Default::default);
    rgb.par_chunks_exact_mut(TILE_TEX_RES * 3)
        .zip(rock_rows.into_par_iter().zip(kind_rows).zip(space_rows).zip(shore_rows))
        .enumerate()
        .for_each(|(py, (row, (((rock_row, kind_row), space_row), shore_row)))| {
            for px in 0..TILE_TEX_RES {
                let c = canvas.pixel(px, py);
                row[px * 3..px * 3 + 3].copy_from_slice(&c.ground);
                if let Some(out) = rock_row.get_mut(px) {
                    *out = c.rock;
                }
                if let Some(out) = kind_row.get_mut(px) {
                    *out = c.kind;
                }
                if let Some(out) = space_row.get_mut(px * 3..px * 3 + 3) {
                    out.copy_from_slice(&c.space);
                }
                if let Some(out) = shore_row.get_mut(px) {
                    *out = c.shore;
                }
            }
        });

    let mut lights = vec![[0u8; light::BYTES]; kinds.len()];
    if physical {
        let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| ground_square(world, terrain, &noises, face, level, x0, y0, side);
        let fields = terrain.heights(face, level, tx, ty, radius_m, &ground);
        let around = light::Window::of_tile(level, tx, ty).map(|w| (w, if w.side > 0 { outlook(world, terrain, &noises, face, &w, radius_m) } else { Vec::new() }));
        let list: Vec<(Key, *const Field)> = fields.iter().map(|(k, f)| (*k, &**f as *const Field)).collect();
        let windows = [0, 1].map(|n| light::Window { heights: around[n].1.as_ptr(), ..around[n].0 });
        let heights = Heights { windows, fields: list.as_ptr(), count: list.len() as i32 };
        lights.par_iter_mut().enumerate().for_each(|(k, out)| {
            // SAFETY: `fields` & `around` outlive what points to them.
            *out = unsafe { light_at(&heights, &samples, &canvas, (k % TILE_TEX_RES, k / TILE_TEX_RES), pixel_m, radius_m) };
        });
    }

    // Trees, boulders & grass standing on the finest tiles
    let scatter = match &cover {
        Some(cover) if flora::SCATTER_LEVELS.contains(&level) => flora::scatter(level, cover, &samples, pad_res, &heights, pixel_m, (face, tx, ty)),
        _ => Vec::new(),
    };
    let mut out = Vec::with_capacity(heights.len() * 8 + rgb.len() + 16 + ROCK_TEX_RES * ROCK_TEX_RES * 4 + kinds.len() * (1 + light::BYTES + SHORE_BYTES) + space.len() + scatter.len());
    for h in heights {
        out.extend_from_slice(&h.to_le_bytes());
    }
    out.extend_from_slice(&rgb);
    // How much the rocks of each corner are layered, for the walls drawn by the browser
    for (x, y) in [(1, 1), (TILE_TEX_RES, 1), (1, TILE_TEX_RES), (TILE_TEX_RES, TILE_TEX_RES)] {
        out.extend_from_slice(&samples[y * pad_res + x].rock.bedding().to_le_bytes());
    }
    if !rocks.is_empty() {
        for y in 0..ROCK_TEX_RES {
            for x in 0..ROCK_TEX_RES {
                let at = 2 * (y * TILE_TEX_RES + x);
                let four = [at, at + 1, at + TILE_TEX_RES, at + TILE_TEX_RES + 1].map(|k| rocks[k]);
                out.extend([0, 1, 2, 3].map(|k| (four.iter().map(|c| u32::from(c[k])).sum::<u32>() / 4) as u8));
            }
        }
    }
    out.extend_from_slice(&kinds);
    out.extend_from_slice(lights.as_flattened());
    out.extend_from_slice(&space);
    out.extend_from_slice(shores.as_flattened());
    for top in tops {
        out.extend_from_slice(&top.to_le_bytes());
    }
    out.extend_from_slice(&scatter);
    let mut grids = SAMPLE_GRIDS.lock().unwrap();
    if grids.len() < MAX_SAMPLE_GRIDS {
        grids.push(samples);
    }
    out
}

/// What the map shows at one exact point, to a few meters.
pub struct Inspection {
    /// Drawn altitude; under water, that of the bottom.
    pub elevation_m: f32,
    pub slope_deg: f32,
    pub season_temperature_c: f32,
    pub season_moisture: f32,
    pub annual_temperature_c: f32,
    pub annual_moisture: f32,
    pub biome: Biome,
    /// What covers the ground & the altitude of permanent snow (m), on land only.
    pub surface: Option<(Surface, f32)>,
    /// Waters: reef cover & suitability for corals in `[0, 1]`, mud of rivers (mg/l); at sea only.
    pub sea: Option<(f32, f32, f32)>,
    pub landform: Option<&'static str>,
    /// Beds under the point.
    pub rock: Exposure,
    /// Flow of the river under the point, in m3/s, and its order.
    pub river_m3s: f32,
    pub river_order: u8,
    /// Level & saltiness of the lake covering the point.
    pub lake: Option<(f32, bool)>,
    /// Cell of the simulation & plate under the point, as drawn on the map of plates.
    pub nearest_cell: usize,
    pub plate_cell: usize,
    /// Weights of the cells around, for fields that vary slowly.
    pub weights: [(usize, f32); 7],
}

/// Ground & rocks at many points about `spacing_m` apart, as drawn on tiles whose pixels are that size.
pub(crate) fn ground_line(world: &WorldSnapshot, terrain: &Terrain, dirs: &[[f64; 3]], spacing_m: f32) -> Vec<Under> {
    let noises = Noises::new(world);
    let radius_m = world.params.planet.radius_km * 1000.0;
    let pixel_at_0 = 2.0 * 0.7854 * radius_m / (TILE_TEX_RES - 1) as f32;
    let level = (pixel_at_0 / spacing_m.max(1.0)).log2().round().clamp(2.0, 13.0) as u8;
    let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| {
        ground_square(world, terrain, &noises, face, level, x0, y0, side)
    };
    let size = f64::from((1i32 << level) * (TILE_TEX_RES as i32 - 1));
    dirs.par_iter()
        .map(|&d| {
            let (face, u, v) = face_of_fine(d);
            let (x, y) = (((u + 1.0) * 0.5 * size).round() as i32, ((v + 1.0) * 0.5 * size).round() as i32);
            let eroded = terrain.sample(face, level, x - 1, y - 1, 3, radius_m, &ground);
            let grid = CoarseGrid::new(world, &noises, face, level, x - 1, y - 1, 3);
            let pixel_m = grid.flags.pixel_rad * radius_m;
            let steep = (eroded[5].relief_m - eroded[3].relief_m).hypot(eroded[7].relief_m - eroded[1].relief_m) / (2.0 * pixel_m);
            let p = pixel_dir(face, level, x, y);
            let near = world.mesh.nearest_cell(p);
            let at = |i: i32, j: i32| {
                let (x, y) = (x - 1 + i, y - 1 + j);
                let q = pixel_dir(face, level, x, y);
                let c = grid.node(&grid.line(y), x);
                evaluate_point_fast(world, terrain, q, &c, world.mesh.nearest_cell_from(q, near), level, &grid.flags, &noises, eroded[(j * 3 + i) as usize], steep, fine_pixel_dir(face, level, x, y), true)
            };
            let mut s = at(1, 1);
            if s.coast.bold.max(s.coast.beach_m) > 0.0 && s.elev_m > 0.0 {
                let mut around: Vec<SampledPoint> = (0..9).map(|k| if k == 4 { s } else { at(k % 3, k / 3) }).collect();
                cut_cliffs(&noises.micro, &mut around, 3, pixel_m, radius_m, &|i, j| fine_pixel_dir(face, level, x - 1 + i as i32, y - 1 + j as i32));
                s = around[4];
            }
            let weights = world.mesh.smooth_weights(p, near);
            let mix = |v: &[f32]| weights.iter().map(|&(i, w)| v[i] * w).sum::<f32>();
            Under {
                elevation_m: s.elev_m,
                rock: s.rock,
                cover_m: Under::cover_thickness(s.rock.cover, mix(&world.traces.sediment_m)),
                crust_km: mix(&world.tectonics.crust_thickness_km),
                continental: s.rock.suite != Suite::OceanFloor && world.tectonics.is_continental[near],
            }
        })
        .collect()
}

/// Altitude of the highest summit, or of the deepest sea floor, as `inspect` finds it there: cells of the
/// simulation only know the mean of tens of km. `tile` draws one in the `Elevation` layer, or gives up.
pub fn extreme(world: &WorldSnapshot, terrain: &Terrain, highest: bool, tile: impl Fn(u8, u8, u32, u32) -> Option<Vec<u8>>) -> Option<f32> {
    const LAST: usize = TILE_MESH_RES - 1;
    let rank = |e: f32| if highest { e } else { -e };
    let h = &world.elevation.elevation_m;
    let mut cells: Vec<usize> = (0..h.len()).collect();
    // Those whose tiles are searched first
    let first = (cells.len() / 270).clamp(600, 2400);
    cells.select_nth_unstable_by(first, |&a, &b| rank(h[b]).total_cmp(&rank(h[a])));
    let mut tiles: Vec<(u8, u32, u32)> = cells[..first]
        .iter()
        .map(|&c| {
            let (face, u, v) = crate::terrain::face_of(world.mesh.positions[c]);
            let at = |p: f64| (((p + 1.0) * 0.5 * f64::from(1u32 << FIRST_LEVEL)) as u32).min((1 << FIRST_LEVEL) - 1);
            (face, at(u), at(v))
        })
        .collect();
    tiles.sort_unstable();
    tiles.dedup();
    let mut best = (0, 0, 0);
    // One more level: vertices lie on every other pixel.
    for level in FIRST_LEVEL..=LAST_LEVEL + 1 {
        // The best point of each quarter, which is a tile of the next level
        let mut quarters = Vec::new();
        for &(face, tx, ty) in &tiles {
            let drawn = tile(face, level, tx, ty)?;
            let mut tops = [(f32::MIN, (face, 0, 0), (0, 0)); 4];
            for (k, bytes) in drawn.chunks_exact(4).take(TILE_MESH_RES * TILE_MESH_RES).enumerate() {
                let (x, y) = (k % TILE_MESH_RES, k / TILE_MESH_RES);
                let (qx, qy) = (2 * x / TILE_MESH_RES, 2 * y / TILE_MESH_RES);
                let e = rank(f32::from_le_bytes(bytes.try_into().unwrap()));
                if e > tops[2 * qy + qx].0 {
                    let pixel = |t: u32, m: usize| ((t as usize * LAST + m) * (TILE_TEX_RES - 1) / LAST) as i32;
                    tops[2 * qy + qx] = (e, (face, 2 * tx + qx as u32, 2 * ty + qy as u32), (pixel(tx, x), pixel(ty, y)));
                }
            }
            quarters.extend(tops);
        }
        quarters.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (_, (face, ..), (x, y)) = quarters[0];
        best = (face, x / 2, y / 2);
        // From one level to the next, summits gain up to 700 m at first, but only a few in the end.
        let kept = match level {
            0..=5 => 40,
            6 => 12,
            7 => 8,
            _ => 4,
        };
        tiles = quarters.iter().take(kept).map(|q| q.1).collect();
    }
    let (face, x, y) = best;
    let around = (-3..=3).flat_map(|j| (-3..=3).map(move |i| fine_pixel_dir(face, LAST_LEVEL, x + i, y + j)));
    around.map(|dir| rank(inspect(world, terrain, dir).elevation_m)).max_by(f32::total_cmp).map(rank)
}

/// Evaluates the ground at a unit direction exactly as the most detailed tiles draw it.
pub fn inspect(world: &WorldSnapshot, terrain: &Terrain, dir: [f64; 3]) -> Inspection {
    const LEVEL: u8 = 14;
    let noises = Noises::new(world);
    let radius_m = world.params.planet.radius_km * 1000.0;
    let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| {
        ground_square(world, terrain, &noises, face, level, x0, y0, side)
    };
    let (face, u, v) = face_of_fine(dir);
    let size = f64::from((1i32 << LEVEL) * (TILE_TEX_RES as i32 - 1));
    let (x, y) = (((u + 1.0) * 0.5 * size).round() as i32, ((v + 1.0) * 0.5 * size).round() as i32);
    // The pixel & its neighbors, for the slope
    let eroded = terrain.sample(face, LEVEL, x - 1, y - 1, 3, radius_m, &ground);
    let grid = CoarseGrid::new(world, &noises, face, LEVEL, x - 1, y - 1, 3);
    let pixel_m = grid.flags.pixel_rad * radius_m;
    let steep = (eroded[5].relief_m - eroded[3].relief_m).hypot(eroded[7].relief_m - eroded[1].relief_m) / (2.0 * pixel_m);
    let at = |i: i32, j: i32| {
        let (x, y) = (x - 1 + i, y - 1 + j);
        let d = pixel_dir(face, LEVEL, x, y);
        let c = grid.node(&grid.line(y), x);
        let near = world.mesh.nearest_cell(d);
        let e = eroded[(j * 3 + i) as usize];
        evaluate_point_fast(world, terrain, d, &c, near, LEVEL, &grid.flags, &noises, e, steep, fine_pixel_dir(face, LEVEL, x, y), true)
    };
    let mut around: Vec<SampledPoint> = (0..9).map(|k| at(k % 3, k / 3)).collect();
    cut_cliffs(&noises.micro, &mut around, 3, pixel_m, radius_m, &|i, j| fine_pixel_dir(face, LEVEL, x - 1 + i as i32, y - 1 + j as i32));
    let s = around[4];
    let slope = (around[5].elev_m - around[3].elev_m).hypot(around[7].elev_m - around[1].elev_m) / (2.0 * pixel_m);
    let d = pixel_dir(face, LEVEL, x, y);
    let plate_cell = world.mesh.nearest_cell_from(wander(world, &noises.macro_, d, f32::INFINITY), s.nearest_cell);
    let landform = match s.volcano.kind {
        Some(VolcanoKind::Strato) => Some("Stratovolcan"),
        Some(VolcanoKind::Shield) => Some("Volcan bouclier (point chaud)"),
        Some(VolcanoKind::Caldera) => Some("Caldeira"),
        Some(VolcanoKind::CinderField) => Some("Champ de cônes volcaniques"),
        Some(VolcanoKind::Atoll) => Some("Atoll"),
        Some(VolcanoKind::Guyot) => Some("Guyot (volcan englouti)"),
        None if s.elev_m <= 0.0 => None,
        None if s.form.karst > 0.4 => Some("Karst à pitons"),
        None if s.beach.share > 0.5 => Some(if s.beach.shingle > 0.5 { "Plage de galets" } else { "Plage de sable" }),
        None if s.form.cliff > 0.3 => Some("Falaise côtière"),
        None if s.form.dyke > 0.4 => Some("Dyke (muraille de lave)"),
        None if s.form.hoodoo > 0.25 => Some("Cheminées de fées"),
        None if s.form.dome > 0.3 => Some("Dôme granitique / chaos de boules"),
        None if s.form.doline > 0.3 => Some("Doline (karst)"),
        None if s.form.salt_dome > 0.4 => Some("Dôme de sel (diapir)"),
        None if s.form.badland > 0.4 => Some("Badlands"),
        None if s.form.trap > 0.4 => Some("Trapps en escalier"),
        None if s.form.mesa > 0.4 => Some("Plateaux en gradins (mésas)"),
        None if s.form.dune > 0.4 => Some("Mer de dunes"),
        None if s.salt > 0.4 => Some("Désert de sel"),
        None if s.delta > 0.4 => Some("Delta"),
        None if s.gravel > 0.4 => Some("Rivière en tresses"),
        None if s.flood > 0.6 => Some("Plaine inondable"),
        None if s.glacial > 0.5 && s.alpine > 0.4 => Some("Vallée glaciaire"),
        None if s.alpine > 0.5 => Some("Haute montagne"),
        None => None,
    };
    let (surface, sea) = if s.elev_m > 0.0 {
        let site = surface_site(world, d, &s, slope);
        (Some((strip_beach(settle(site.surface(), &s), &s), site.snowline_m(world.params.climate.lapse_rate_c_per_km))), None)
    } else {
        let sea = sea_at(world, d, &s);
        (None, Some((sea.reef, sea.suitable, sea.sediment_mg_l)))
    };
    let biome = match (&surface, sea) {
        (Some((ground, _)), _) => ground.biome,
        (_, sea) => sea_biome(s.elev_m, s.temp_c, sea.map_or(0.0, |sea| sea.0)),
    };
    Inspection {
        elevation_m: s.elev_m,
        slope_deg: slope.atan().to_degrees(),
        season_temperature_c: s.season_temp_c,
        season_moisture: s.season_moisture,
        annual_temperature_c: s.temp_c,
        annual_moisture: s.moisture,
        biome,
        surface,
        sea,
        landform,
        rock: s.rock,
        river_m3s: world_sim::rivers::flow_m3s(s.river_size * s.river_size, world.params.planet.radius_km),
        river_order: if s.river_size > 0.0 { s.order as u8 } else { 0 },
        lake: (s.water_kind != 0).then_some((s.elev_m, s.water_kind == 3 && s.temp_c >= 0.0)),
        nearest_cell: s.nearest_cell,
        plate_cell,
        weights: world.mesh.smooth_weights(d, s.nearest_cell),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_core::WorldParams;
    use world_sim::WorldPipeline;

    /// Worlds that some tests judge together: a single one may be a lucky draw, or an unlucky one.
    /// Their bounds hold for all five. Measured on 2026-12-31: slopes of 12.5 degrees, 1.9 % of trenches, no river point
    /// that climbs by more than 1 m, and 0.3 % of points of coasts that differ.
    const SEEDS: [&str; 5] = ["terra-001", "alpha", "beta", "gamma", "delta"];

    /// Measures the world of each seed, all at once.
    fn on_seeds<T: Send>(subdivision: u32, measure: impl Fn(&WorldSnapshot, &Terrain, &Noises) -> T + Sync) -> Vec<T> {
        std::thread::scope(|s| {
            let measure = &measure;
            let runs = SEEDS.map(|seed| {
                s.spawn(move || {
                    let mut params = WorldParams::from_preset("terrestre", seed);
                    params.mesh.subdivision = subdivision;
                    let world = WorldPipeline::new().generate(params);
                    measure(&world, &Terrain::new(&world), &Noises::new(&world))
                })
            });
            runs.into_iter().map(|run| run.join().unwrap()).collect()
        })
    }

    fn mean(of: impl ExactSizeIterator<Item = f32>) -> f32 {
        let count = of.len() as f32;
        of.sum::<f32>() / count
    }

    #[test]
    fn lod_tile_binary_size_and_high_zoom_determinism() {
        let mut pipe = WorldPipeline::new();
        let mut params = WorldParams::default();
        params.mesh.subdivision = 4;
        let world = pipe.generate(params);

        let terrain = Terrain::new(&world);
        let t1 = render_lod_tile_binary(&world, &terrain, 0, 17, 65536, 65536, RenderLayer::Physical);
        let t2 = render_lod_tile_binary(&world, &Terrain::new(&world), 0, 17, 65536, 65536, RenderLayer::Physical);
        let expected_len = 2 * TILE_MESH_RES * TILE_MESH_RES * 4 + TILE_TEX_RES * TILE_TEX_RES * 3 + 16 + ROCK_TEX_RES * ROCK_TEX_RES * 4 + TILE_TEX_RES * TILE_TEX_RES * (1 + light::BYTES + SHORE_BYTES);
        assert_eq!(t1.len(), expected_len);
        // Tiles seen from afar also carry the colors of a satellite view.
        let far = render_lod_tile_binary(&world, &terrain, 0, satellite::LAST_LEVEL, 0, 0, RenderLayer::Physical);
        assert_eq!(far.len(), expected_len + TILE_TEX_RES * TILE_TEX_RES * 3);
        assert_eq!(t1, t2);
    }

    #[test]
    fn eroded_tiles_join_without_cracks() {
        let mut params = WorldParams::default();
        params.mesh.subdivision = 5;
        check_joins(&WorldPipeline::new().generate(params));
    }

    /// The finest worlds are drawn as well as the others: one is enough to tell, being long to make.
    #[test]
    fn fine_worlds_are_drawn_as_well() {
        let mut params = WorldParams::default();
        params.mesh.subdivision = 8;
        let world = WorldPipeline::new().generate(params);
        check_joins(&world);
        let (terrain, noises) = (Terrain::new(&world), Noises::new(&world));
        let (points, climbs, worst, missing) = climbs_of(&world, &terrain, &noises);
        println!("{points} points of rivers, {climbs} climb, by up to {worst:.0} m, {missing} without water");
        assert!(points > 1000 && climbs * 200 <= points && missing * 4 < points, "{climbs} of {points} points climb, {missing} have no water");
        // No pixel is lost, from the whole planet down to the ground.
        for (level, x, y) in [(0u8, 0u32, 0u32), (1, 1, 0), (2, 2, 2), (4, 7, 9), (6, 30, 40), (10, 500, 520), (14, 8000, 8100)] {
            for face in 0..6 {
                let samples = sample_tile(&world, &terrain, &noises, face, level, x, y);
                assert!(samples.iter().all(|s| s.elev_m.is_finite() && (-11_500.0..10_000.0).contains(&s.elev_m) && s.temp_c.is_finite() && s.moisture.is_finite()), "{face}/{level}/{x}/{y}");
            }
        }
    }

    /// Neighboring tiles must meet at the same height, also across the edges of the cube.
    fn check_joins(world: &WorldSnapshot) {
        // Separate caches: a tile must not depend on what was computed before it.
        let heights = |face: u8, level: u8, x: u32, y: u32| -> Vec<f32> {
            let tile = render_lod_tile_binary(world, &Terrain::new(world), face, level, x, y, RenderLayer::Physical);
            tile[..TILE_MESH_RES * TILE_MESH_RES * 4]
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect()
        };
        let last = TILE_MESH_RES - 1;
        let (mut land, mut worst) = (0, 0.0f32);
        for level in [3u8, 5, 8] {
            let n = 1u32 << level;
            for k in 0..3 {
                let y = (2 * k + 1) * n / 7;
                // Side by side on a face, then on both sides of the edge between +Z and +X.
                let pairs = [((4, n / 2 - 1), (4, n / 2)), ((4, n - 1), (0, 0))];
                for ((fa, xa), (fb, xb)) in pairs {
                    let (a, b) = (heights(fa, level, xa, y), heights(fb, level, xb, y));
                    for row in 0..TILE_MESH_RES {
                        let (ha, hb) = (a[row * TILE_MESH_RES + last], b[row * TILE_MESH_RES]);
                        if ha <= 0.0 || hb <= 0.0 {
                            continue;
                        }
                        land += 1;
                        let gap = (ha - hb).abs();
                        if fa == fb {
                            assert!(gap < 2e-6, "level {level}, face {fa}, row {row}: {ha} {hb}");
                        } else {
                            worst = worst.max(gap);
                        }
                    }
                }
            }
        }
        assert!(land > 100, "Only {land} land points checked");
        // The coarse fields of two faces are sampled at different points: they agree to ~25 m
        // (0.034 stands for 8000 m), which the skirts of the tiles hide.
        assert!(worst < 1.2e-4, "gap of {worst} between faces");
    }

    /// Follows rivers from their source to the sea on the ground that is really drawn: how many points, how many of them
    /// climb, by how much at most (m), and how many show no water.
    fn climbs_of(world: &WorldSnapshot, terrain: &Terrain, noises: &Noises) -> (usize, usize, f32, usize) {
        let net = &world.rivers;
        const LEVEL: u8 = 9;
        let span = TILE_TEX_RES as i32 - 1;
        let size = f64::from((1i32 << LEVEL) * span);
        let radius_m = world.params.planet.radius_km * 1000.0;
        let pixel_rad = (2.0 / size * 0.7854) as f32;
        let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| {
            ground_square(world, terrain, noises, face, level, x0, y0, side)
        };
        // Water & height drawn at the pixel under `dir`.
        let drawn = |dir: Vec3| -> SampledPoint {
            let (face, u, v) = crate::terrain::face_of(dir);
            let (x, y) = (((u + 1.0) * 0.5 * size).round() as i32, ((v + 1.0) * 0.5 * size).round() as i32);
            let grid = CoarseGrid::new(world, noises, face, LEVEL, x, y, 1);
            let c = grid.node(&grid.line(y), x);
            let d = pixel_dir(face, LEVEL, x, y);
            let eroded = terrain.sample(face, LEVEL, x, y, 1, radius_m, &ground)[0];
            let fine = crate::terrain::fine_pixel_dir(face, LEVEL, x, y);
            evaluate_point_fast(world, terrain, d, &c, world.mesh.nearest_cell(d), LEVEL, &grid.flags, noises, eroded, 0.0, fine, true)
        };
        let is_river = |i: usize| net.strahler[i] > 0 && net.discharge[i].sqrt() > 0.012;
        let mut fed = vec![false; world.mesh.cell_count()];
        for i in (0..fed.len()).filter(|&i| is_river(i)) {
            fed[net.receiver[i] as usize] = true;
        }
        let heads: Vec<usize> = (0..fed.len()).filter(|&i| is_river(i) && !fed[i]).collect();
        let (mut points, mut climbs, mut worst, mut missing) = (0, 0, 0.0f32, 0);
        for &head in heads.iter().step_by((heads.len() / 30).max(1)) {
            let (mut cell, mut lowest) = (head, f32::MAX);
            // Largest size met so far: rivers only grow, so a smaller one is a tributary.
            let mut carried = 0.009f32;
            let mut end = None;
            for _ in 0..40 {
                if world.elevation.elevation_m[cell] <= 0.0 || net.receiver[cell] as usize == cell {
                    break;
                }
                let course = net.course(cell);
                // A tributary ends inside the cell, whose main river comes from higher up.
                if course.first().zip(end).is_some_and(|(a, b): (&Vec3, Vec3)| (*a - b).length() > 1e-5) {
                    (lowest, carried) = (f32::MAX, 0.009);
                }
                end = course.last().copied();
                for pair in course.windows(2) {
                    // Meanders shift the water sideways: look for it across the valley.
                    let across = pair[0].cross(pair[1] - pair[0]).normalize();
                    // From where the map draws this point: a winding river may cross that line twice.
                    let start = net.drawn_at(&noises.valley, pair[0], 0.85 / pixel_rad);
                    let near = world.mesh.nearest_cell(start);
                    let wet = (0..1100).map(|k| (if k % 2 == 0 { k } else { -k }) as f32 * 0.25 * pixel_rad).find_map(|shift| {
                        let p = (start + across * shift).normalize();
                        let r = net.sample(&world.mesh, &noises.valley, p, near, pixel_rad, 0.85 / pixel_rad);
                        // Not the streams around, whose beds lie higher: some are as large as a young river.
                        // Nor the arms of a delta nearby.
                        (r.water > 0.75 && r.size > 0.97 * carried && r.inland > 0.05 && r.order > CELL_ORDER).then_some((p, r.size))
                    });
                    let Some((p, size)) = wet else {
                        missing += 1;
                        continue;
                    };
                    carried = carried.max(size);
                    let s = drawn(p);
                    if s.elev_m <= 0.0 {
                        continue; // Bottom of a fjord: the sea covers it.
                    }
                    if s.water_kind != 0 {
                        lowest = lowest.min(s.elev_m);
                        continue;
                    }
                    points += 1;
                    let climb = s.elev_m - lowest;
                    climbs += (climb > 2.0) as usize;
                    worst = worst.max(climb);
                    lowest = lowest.min(s.elev_m);
                }
                cell = net.receiver[cell] as usize;
            }
        }
        (points, climbs, worst, missing)
    }

    #[test]
    fn drawn_rivers_never_climb() {
        let found = on_seeds(6, climbs_of);
        println!("Points of rivers, those that climb, the worst climb (m), and points without water: {found:?}");
        let (points, climbs) = found.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        let worst = mean(found.iter().map(|f| f.2));
        assert!(points > 1000, "Only {points} points followed");
        // Beside a lower river, the ground may still fall below the bed.
        assert!(climbs * 500 <= points && worst < 5.0, "{climbs} of {points} points climb, by up to {worst:.0} m in each world");
    }

    /// Rivers dig their valleys: water runs down along every brook, with higher ground on both sides.
    #[test]
    fn brooks_run_down_the_bottom_of_valleys() {
        let mut params = WorldParams::default();
        params.mesh.subdivision = 7;
        let world = WorldPipeline::new().generate(params);
        let (terrain, noises) = (Terrain::new(&world), Noises::new(&world));
        let (net, h) = (&world.rivers, &world.elevation.elevation_m);
        const LEVEL: u8 = 9;
        let span = TILE_TEX_RES as i32 - 1;
        let size = f64::from((1i32 << LEVEL) * span);
        let radius_m = world.params.planet.radius_km * 1000.0;
        let pixel_rad = (2.0 / size * 0.7854) as f32;
        let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| {
            ground_square(&world, &terrain, &noises, face, level, x0, y0, side)
        };
        let drawn = |dir: Vec3| -> SampledPoint {
            let (face, u, v) = crate::terrain::face_of(dir);
            let (x, y) = (((u + 1.0) * 0.5 * size).round() as i32, ((v + 1.0) * 0.5 * size).round() as i32);
            let grid = CoarseGrid::new(&world, &noises, face, LEVEL, x, y, 1);
            let c = grid.node(&grid.line(y), x);
            let d = pixel_dir(face, LEVEL, x, y);
            let eroded = terrain.sample(face, LEVEL, x, y, 1, radius_m, &ground)[0];
            let fine = crate::terrain::fine_pixel_dir(face, LEVEL, x, y);
            evaluate_point_fast(&world, &terrain, d, &c, world.mesh.nearest_cell(d), LEVEL, &grid.flags, &noises, eroded, 0.0, fine, true)
        };
        let rugged = |i: usize| {
            let drop = world.mesh.neighbors_of(i).iter().map(|&nb| (h[nb as usize] - h[i]).abs()).fold(0.0, f32::max);
            drop > 500.0 && h[i] > 400.0 && world.annual_climate.temperature_c[i] > 0.0 && net.discharge_m3s(i, 6371.0) > 5.0
        };
        let hills: Vec<usize> = (0..h.len()).filter(|&i| rugged(i) && world.lakes.lake_at(i).is_none()).collect();
        let (mut points, mut climbs, mut worst, mut banks, mut low_banks) = (0, 0, 0.0f32, 0, 0);
        for &cell in hills.iter().step_by((hills.len() / 24).max(1)) {
            for course in net.brooks(&world.mesh, cell) {
                let mut lowest = f32::MAX;
                let at: Vec<Vec3> = course.iter().map(|&(p, _)| net.drawn_at(&noises.valley, p, 0.85 / pixel_rad)).collect();
                for (pair, &(_, size)) in at.windows(2).zip(&course) {
                    if size < 0.0008 {
                        continue;
                    }
                    let (here, along) = (pair[0], pair[1] - pair[0]);
                    let s = drawn(here);
                    if s.elev_m <= 0.0 || s.water_kind != 0 || s.volcano.summit > 0.0 {
                        continue;
                    }
                    points += 1;
                    let climb = s.elev_m - lowest;
                    climbs += (climb > 5.0) as usize;
                    worst = worst.max(climb);
                    lowest = lowest.min(s.elev_m);
                    // Slopes on both sides, ~700 m away.
                    let across = here.cross(along).normalize() * 1.1e-4;
                    for side in [across, across * -1.0] {
                        banks += 1;
                        low_banks += (drawn((here + side).normalize()).elev_m < s.elev_m - 3.0) as usize;
                    }
                }
            }
        }
        println!("{points} points of brooks: {climbs} climbing, worst {worst:.0} m; {low_banks} of {banks} banks lie lower");
        assert!(points > 500, "Only {points} points");
        assert!(climbs * 100 <= points, "{climbs} of {points} points climb, by up to {worst:.0} m");
        assert!(low_banks * 25 <= banks, "{low_banks} of {banks} banks lie below their brook");
    }

    /// Plains roll by a few meters, and their rivers run below their banks, never on embankments.
    #[test]
    fn rivers_of_plains_run_below_their_banks() {
        const LEVEL: u8 = 13;
        let world = WorldPipeline::new().generate(WorldParams::default());
        let (terrain, noises) = (Terrain::new(&world), Noises::new(&world));
        let (net, h) = (&world.rivers, &world.elevation.elevation_m);
        let size = f64::from((1i32 << LEVEL) * (TILE_TEX_RES as i32 - 1));
        let radius_m = world.params.planet.radius_km * 1000.0;
        let pixel_rad = (2.0 / size * 0.7854) as f32;
        let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| {
            ground_square(&world, &terrain, &noises, face, level, x0, y0, side)
        };
        let drawn = |dir: Vec3| -> SampledPoint {
            let (face, u, v) = crate::terrain::face_of(dir);
            let (x, y) = (((u + 1.0) * 0.5 * size).round() as i32, ((v + 1.0) * 0.5 * size).round() as i32);
            let grid = CoarseGrid::new(&world, &noises, face, LEVEL, x, y, 1);
            let c = grid.node(&grid.line(y), x);
            let d = pixel_dir(face, LEVEL, x, y);
            let eroded = terrain.sample(face, LEVEL, x, y, 1, radius_m, &ground)[0];
            evaluate_point_fast(&world, &terrain, d, &c, world.mesh.nearest_cell(d), LEVEL, &grid.flags, &noises, eroded, 0.0, fine_pixel_dir(face, LEVEL, x, y), true)
        };
        let drop = |i: usize| world.mesh.neighbors_of(i).iter().map(|&nb| (h[nb as usize] - h[i]).abs()).fold(0.0, f32::max);
        let flat = |i: usize| h[i] > 25.0 && drop(i) < 120.0 && net.discharge_m3s(i, 6371.0) > 200.0 && world.annual_climate.temperature_c[i] > 2.0;
        let cells: Vec<usize> = (0..h.len()).filter(|&i| flat(i) && world.lakes.lake_at(i).is_none()).collect();
        let (mut banks, mut low, mut worst, mut rolls) = (0, 0, 0.0f32, Vec::new());
        for &cell in cells.iter().step_by((cells.len() / 12).max(1)) {
            let course = net.course(cell);
            let (a, b) = (net.drawn_at(&noises.valley, course[3], 0.85 / pixel_rad), net.drawn_at(&noises.valley, course[4], 0.85 / pixel_rad));
            let across = a.cross(b - a).normalize() * (25.0 / radius_m);
            let line: Vec<SampledPoint> = (-100..=100).map(|k| drawn((a + across * k as f32).normalize())).collect();
            for k in 6..line.len() - 6 {
                // Water of a river & dry ground ~100 m further
                for other in [k - 5, k + 5] {
                    let (w, g) = (&line[k], &line[other]);
                    if w.river > 0.9 && w.river_size > 0.009 && w.elev_m > 1.0 && g.river < 0.05 && g.water_kind == 0 {
                        banks += 1;
                        low += (g.elev_m < w.elev_m - 1.0) as usize;
                        worst = worst.max(w.elev_m - g.elev_m);
                    }
                }
            }
            let (lo, hi) = line.iter().fold((f32::MAX, f32::MIN), |(lo, hi), s| (lo.min(s.elev_m), hi.max(s.elev_m)));
            rolls.push(hi - lo);
        }
        rolls.sort_by(f32::total_cmp);
        println!("{banks} banks, {low} below the water, by up to {worst:.1} m; relief over 5 km: {rolls:.0?}");
        assert!(banks > 30, "Only {banks} banks");
        assert!(low * 50 <= banks, "{low} of {banks} banks lie below the water, by up to {worst:.1} m");
        assert!(rolls[rolls.len() / 4] > 3.0, "Plains are too flat: {rolls:?}");
    }

    /// Brooks of plains & low hills lie in gentle hollows, not at the bottom of trenches.
    #[test]
    fn brooks_of_low_country_have_no_canyons() {
        const LEVEL: u8 = 13;
        let world = WorldPipeline::new().generate(WorldParams::default());
        let (terrain, noises) = (Terrain::new(&world), Noises::new(&world));
        let (net, h) = (&world.rivers, &world.elevation.elevation_m);
        let size = f64::from((1i32 << LEVEL) * (TILE_TEX_RES as i32 - 1));
        let radius_m = world.params.planet.radius_km * 1000.0;
        let pixel_rad = (2.0 / size * 0.7854) as f32;
        let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| {
            ground_square(&world, &terrain, &noises, face, level, x0, y0, side)
        };
        let drawn = |dir: Vec3| -> SampledPoint {
            let (face, u, v) = crate::terrain::face_of(dir);
            let (x, y) = (((u + 1.0) * 0.5 * size).round() as i32, ((v + 1.0) * 0.5 * size).round() as i32);
            let grid = CoarseGrid::new(&world, &noises, face, LEVEL, x, y, 1);
            let c = grid.node(&grid.line(y), x);
            let d = pixel_dir(face, LEVEL, x, y);
            let eroded = terrain.sample(face, LEVEL, x, y, 1, radius_m, &ground)[0];
            evaluate_point_fast(&world, &terrain, d, &c, world.mesh.nearest_cell(d), LEVEL, &grid.flags, &noises, eroded, 0.0, fine_pixel_dir(face, LEVEL, x, y), true)
        };
        let drop = |i: usize| world.mesh.neighbors_of(i).iter().map(|&nb| (h[nb as usize].max(0.0) - h[i]).abs()).fold(0.0, f32::max);
        let low = |i: usize| h[i] > 25.0 && drop(i) < 260.0 && net.discharge_m3s(i, 6371.0) > 20.0 && world.annual_climate.temperature_c[i] > 2.0;
        let cells: Vec<usize> = (0..h.len()).filter(|&i| low(i) && world.lakes.lake_at(i).is_none()).collect();
        // The highest bank, and the lowest of both: at the foot of a hillside, only one is high.
        let (mut walls, mut trench_m): (Vec<f32>, f32) = (Vec::new(), 0.0);
        for &cell in cells.iter().step_by((cells.len() / 14).max(1)) {
            for course in net.brooks(&world.mesh, cell).iter().filter(|c| c[2].1 > 0.0016).take(8) {
                let a = net.drawn_at(&noises.valley, course[1].0, 0.85 / pixel_rad);
                let b = net.drawn_at(&noises.valley, course[2].0, 0.85 / pixel_rad);
                let across = a.cross(b - a).normalize() * (10.0 / radius_m);
                let line: Vec<SampledPoint> = (-24..=24).map(|k| drawn((a + across * k as f32).normalize())).collect();
                // Highest ground within ~50 m of the water
                for k in 5..line.len() - 5 {
                    if line[k].river > 0.6 && line[k].water_kind == 0 {
                        let top = |side: &[SampledPoint]| side.iter().map(|s| s.elev_m).fold(f32::MIN, f32::max) - line[k].elev_m;
                        let (left, right) = (top(&line[k - 5..=k]), top(&line[k..=k + 5]));
                        walls.push(left.max(right));
                        trench_m = trench_m.max(left.min(right));
                    }
                }
            }
        }
        walls.sort_by(f32::total_cmp);
        let q = |f: f32| walls[((walls.len() - 1) as f32 * f) as usize];
        println!("{} brooks' banks 50 m away: median {:.1} m, 90% {:.1} m, 97% {:.1} m, highest {:.1} m; deepest trench {trench_m:.1} m", walls.len(), q(0.5), q(0.9), q(0.97), q(1.0));
        assert!(walls.len() > 60, "Only {} points", walls.len());
        assert!(q(0.9) < 7.0 && trench_m < 16.0, "Brooks in trenches: 90% {:.1} m, deepest {trench_m:.1} m", q(0.9));
    }

    /// Brooks of mountains lie at the bottom of the valleys around them, instead of running in a trench
    /// of their own, between two crests, beside the real valley.
    #[test]
    fn brooks_of_mountains_have_no_trench_of_their_own() {
        const LEVEL: u8 = 13;
        const STEP_M: f32 = 20.0;
        const HALF: usize = 16;
        let found = on_seeds(7, |world, terrain, noises| {
            let (net, h) = (&world.rivers, &world.elevation.elevation_m);
            let size = f64::from((1i32 << LEVEL) * (TILE_TEX_RES as i32 - 1));
            let radius_m = world.params.planet.radius_km * 1000.0;
            let pixel_rad = (2.0 / size * 0.7854) as f32;
            let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| {
                ground_square(world, terrain, noises, face, level, x0, y0, side)
            };
            let drawn = |dir: Vec3| -> SampledPoint {
                let (face, u, v) = crate::terrain::face_of(dir);
                let (x, y) = (((u + 1.0) * 0.5 * size).round() as i32, ((v + 1.0) * 0.5 * size).round() as i32);
                let grid = CoarseGrid::new(world, noises, face, LEVEL, x, y, 1);
                let c = grid.node(&grid.line(y), x);
                let d = pixel_dir(face, LEVEL, x, y);
                let eroded = terrain.sample(face, LEVEL, x, y, 1, radius_m, &ground)[0];
                evaluate_point_fast(world, terrain, d, &c, world.mesh.nearest_cell(d), LEVEL, &grid.flags, noises, eroded, 0.0, fine_pixel_dir(face, LEVEL, x, y), true)
            };
            let drop = |i: usize| world.mesh.neighbors_of(i).iter().map(|&nb| (h[nb as usize].max(0.0) - h[i]).abs()).fold(0.0, f32::max);
            let high = |i: usize| h[i] > 400.0 && drop(i) > 500.0 && net.discharge_m3s(i, 6371.0) > 5.0 && world.annual_climate.temperature_c[i] > 2.0;
            let cells: Vec<usize> = (0..h.len()).filter(|&i| high(i) && world.lakes.lake_at(i).is_none()).collect();
            let (mut sides, mut trenches) = (0usize, 0usize);
            for &cell in cells.iter().step_by((cells.len() / 7).max(1)) {
                let mut spots: Vec<(Vec3, Vec3)> = Vec::new();
                for c in net.brooks(&world.mesh, cell).iter() {
                    for k in 1..c.len() { if c[k].1 > 0.0007 { spots.push((c[k - 1].0, c[k].0)); } }
                }
                let c = net.course(cell);
                for k in 1..c.len() { spots.push((c[k - 1], c[k])); }
                let n = (spots.len() / 22).max(1);
                for (from, to) in spots.into_iter().step_by(n) {
                    let mid = (from + to) * 0.5;
                    let a = net.drawn_at(&noises.valley, mid.normalize(), 0.85 / pixel_rad);
                    let b = net.drawn_at(&noises.valley, to, 0.85 / pixel_rad);
                    let across = a.cross(b - a).normalize() * (STEP_M / radius_m);
                    let line: Vec<SampledPoint> = (0..=2 * HALF).map(|j| drawn((a + across * (j as f32 - HALF as f32)).normalize())).collect();
                    let Some(at) = (HALF - 2..=HALF + 2).filter(|&j| line[j].river > 0.3 && line[j].water_kind == 0).min_by(|&i, &j| line[i].elev_m.total_cmp(&line[j].elev_m)) else { continue };
                    let bed_m = line[at].elev_m;
                    let walk = [line[at..].iter().map(|s| s.elev_m).collect::<Vec<_>>(), line[..=at].iter().rev().map(|s| s.elev_m).collect()];
                    for walk in walk {
                        // Deepest fall behind a crest.
                        let (mut crest, mut fall) = (0.0f32, 0.0f32);
                        for e in walk {
                            crest = crest.max(e - bed_m);
                            if crest > 12.0 { fall = fall.max((crest - (e - bed_m)) / crest * (crest / 40.0).min(1.0)); }
                        }
                        sides += 1;
                        trenches += (fall > 0.5) as usize;
                    }
                }
            }
            (sides, trenches)
        });
        println!("Sides of brooks of mountains, and those that are the wall of a trench: {found:?}");
        let (sides, trenches) = found.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        assert!(sides > 400, "Only {sides} sides");
        assert!(trenches * 30 <= sides, "{trenches} of {sides} sides are the wall of a trench");
    }

    /// Rills follow the hillsides: neither dams nor deep trenches, and always down to a brook.
    #[test]
    fn rills_run_down_the_hillsides() {
        const LEVEL: u8 = 12;
        // One world alone says little: from a seed to another, 1 to 5 % of the points climb.
        let found = on_seeds(7, |world, terrain, noises| {
            let (net, h) = (&world.rivers, &world.elevation.elevation_m);
            let size = f64::from((1i32 << LEVEL) * (TILE_TEX_RES as i32 - 1));
            let radius_m = world.params.planet.radius_km * 1000.0;
            let pixel_rad = (2.0 / size * 0.7854) as f32;
            let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| {
                ground_square(world, terrain, noises, face, level, x0, y0, side)
            };
            let drawn = |dir: Vec3| -> SampledPoint {
                let (face, u, v) = crate::terrain::face_of(dir);
                let (x, y) = (((u + 1.0) * 0.5 * size).round() as i32, ((v + 1.0) * 0.5 * size).round() as i32);
                let grid = CoarseGrid::new(world, noises, face, LEVEL, x, y, 1);
                let c = grid.node(&grid.line(y), x);
                let d = pixel_dir(face, LEVEL, x, y);
                let eroded = terrain.sample(face, LEVEL, x, y, 1, radius_m, &ground)[0];
                evaluate_point_fast(&world, &terrain, d, &c, world.mesh.nearest_cell(d), LEVEL, &grid.flags, noises, eroded, 0.0, fine_pixel_dir(face, LEVEL, x, y), true)
            };
            let hilly = |i: usize| world.mesh.neighbors_of(i).iter().all(|&nb| (h[nb as usize].max(0.0) - h[i]).abs() > 100.0);
            let rainy = |i: usize| h[i] > 200.0 && hilly(i) && world.annual_climate.temperature_c[i] > 2.0 && world.annual_climate.moisture[i] > 0.5;
            let cells: Vec<usize> = (0..h.len()).filter(|&i| rainy(i) && world.lakes.lake_at(i).is_none()).collect();
            let mut shown = 0;
            let (mut points, mut climbs, mut dams, mut trenches, mut sum) = (0, 0, 0, 0, 0.0f32);
            for &cell in cells.iter().step_by(cells.len() / 3) {
                let spring = net.spring_count(&world.mesh, cell) / 2;
                let rills = net.grow_rills(&world.mesh, cell, spring, &|p| {
                    ground_before_rills(world, terrain, noises, net.drawn_at(&noises.valley, p, 0.85 / (2.0 * RILL_PIXEL)))
                });
                for course in world_sim::rivers::RiverNetwork::rill_courses(&rills).iter().step_by(3) {
                    let mut lowest = f32::MAX;
                    for &(p, _) in course {
                        let here = net.drawn_at(&noises.valley, p, 0.85 / pixel_rad);
                        let s = drawn(here);
                        // Dry rills leave no trace on plains.
                        let flat = net.country(&world.mesh, p, world.mesh.nearest_cell(p)).0 > 0.02;
                        if flat || s.elev_m <= 1.0 || s.water_kind != 0 || s.volcano.summit > 0.0 {
                            continue;
                        }
                        points += 1;
                        // Water is hidden where the relief would make it climb.
                        if s.river > 0.15 {
                            climbs += (s.elev_m > lowest + 3.0) as usize;
                            lowest = lowest.min(s.elev_m);
                            shown += 1;
                        }
                        let before = ground_before_rills(world, terrain, noises, net.drawn_at(&noises.valley, p, 0.85 / (2.0 * RILL_PIXEL)));
                        sum += (s.elev_m - before).abs();
                        dams += (s.elev_m > before + 12.0) as usize;
                        trenches += (s.elev_m < before - 30.0) as usize;
                    }
                }
            }
            [points, shown, climbs, dams, trenches, sum as usize]
        });
        let [points, shown, climbs, dams, trenches, sum] = [0, 1, 2, 3, 4, 5].map(|k| found.iter().map(|f| f[k]).sum::<usize>());
        println!("{points} points of rills, {shown} with water: {climbs} climbing, {dams} dams, {trenches} trenches, off by {:.1} m", sum as f32 / points as f32);
        assert!(points > 200, "Only {points} points");
        assert!(climbs * 25 <= points, "{climbs} of {points} points climb");
        assert!((dams + trenches) * 8 <= points, "{dams} dams & {trenches} trenches of {points} points");
    }

    /// High mountains stand at the angle where their slopes fail, ~30 degrees: one face
    /// in ten at most is a sheer wall of bare rock.
    #[test]
    fn mountains_are_steep_but_seldom_sheer() {
        const LEVEL: u8 = 12;
        let found = on_seeds(7, |world, terrain, noises| {
            let (mesh, h, tec) = (&world.mesh, &world.elevation.elevation_m, &world.tectonics);
            let high = |i: usize| {
                let drop = mesh.neighbors_of(i).iter().map(|&n| (h[n as usize] - h[i]).abs()).fold(0.0, f32::max);
                ruggedness(tec.orogeny_lift_m[i] + 0.72 * tec.paleo_relief_m[i], h[i], drop) > 0.8 && h[i] > 1500.0 && world.lakes.lake_at(i).is_none()
            };
            let cells: Vec<usize> = (0..h.len()).filter(|&i| high(i)).collect();
            let n_tiles = 1u32 << LEVEL;
            let side = TILE_TEX_RES + 2;
            let pixel_m = 2.0 / (n_tiles * (TILE_TEX_RES as u32 - 1)) as f32 * 0.7854 * world.params.planet.radius_km * 1000.0;
            let mut slopes = Vec::new();
            // Fewer of them would tell more about those mountains than about all.
            for &cell in cells.iter().step_by((cells.len() / 8).max(1)) {
                let (face, u, v) = crate::terrain::face_of(mesh.positions[cell]);
                let at = |p: f64| (((p + 1.0) * 0.5 * f64::from(n_tiles)) as u32).min(n_tiles - 1);
                let s = sample_tile(world, terrain, noises, face, LEVEL, at(u), at(v));
                // Over ~40 m, as maps of real mountains
                for y in (2..side - 2).step_by(4) {
                    for x in (2..side - 2).step_by(4) {
                        let e = |x: usize, y: usize| s[y * side + x].elev_m;
                        let steep = (e(x + 2, y) - e(x - 2, y)).hypot(e(x, y + 2) - e(x, y - 2)) / (4.0 * pixel_m);
                        slopes.push(steep.atan().to_degrees());
                    }
                }
            }
            slopes.sort_by(f32::total_cmp);
            let median = slopes[slopes.len() / 2];
            let over = |limit: f32| slopes.iter().filter(|&&s| s > limit).count() as f32 / slopes.len() as f32;
            (median, over(45.0), over(60.0))
        });
        for (seed, (median, steep, sheer)) in SEEDS.iter().zip(&found) {
            println!("{seed}: median {median:.1} degrees, {:.1} % above 45, {:.2} % above 60", 100.0 * steep, 100.0 * sheer);
        }
        let (median, sheer) = (mean(found.iter().map(|f| f.0)), mean(found.iter().map(|f| f.2)));
        println!("on average: median {median:.1} degrees, {:.2} % above 60", 100.0 * sheer);
        assert!((10.0..38.0).contains(&median), "Median slope {median:.1} degrees");
        assert!((0.01..0.10).contains(&sheer), "{:.1} % of sheer walls", 100.0 * sheer);
    }

    /// The highest summit is one that a click finds, that no other click beats, and that could stand on Earth.
    /// What the brush asks for is what a click then finds, at once & once rivers have followed.
    #[test]
    fn the_ground_is_as_the_brush_left_it() {
        use world_core::{Stroke, Tool};
        let mut pipeline = WorldPipeline::new();
        let mut params = WorldParams::default();
        let world = pipeline.generate(params.clone());
        let mesh = &world.mesh;
        // Even inland places, mild & rainy, far from each other
        let (h, climate) = (&world.elevation.elevation_m, &world.annual_climate);
        let mut places: Vec<usize> = Vec::new();
        for i in 0..h.len() {
            let even = (150.0..900.0).contains(&h[i]) && world.rivers.coast.drop_m(i) < 90.0 && world.lakes.lake_at(i).is_none();
            let even = even && climate.temperature_c[i] > 5.0 && climate.moisture[i] > 0.45;
            if even && mesh.neighbors_of(i).iter().all(|&nb| h[nb as usize] > 100.0) && places.iter().all(|&o| (mesh.positions[o] - mesh.positions[i]).length() > 0.12) {
                places.push(i);
            }
        }
        assert!(places.len() >= 9 + Biome::PAINTED.len(), "{} places", places.len());
        let stroke = |cell: usize, tool: Tool, radius_km: f32, amount: f32| {
            let (lat, lon) = mesh.positions[cell].to_lat_lon();
            Stroke { tool, radius_km, hardness: 0.6, amount, biome: None, path: vec![[f64::from(lat).to_degrees(), f64::from(lon).to_degrees()]] }
        };
        let hills: Vec<(usize, f32, f32)> = places[..6].iter().zip([(4.0, 300.0), (15.0, 900.0), (60.0, 1500.0), (200.0, 1200.0), (8.0, -60.0), (30.0, 700.0)]).map(|(&i, (km, m))| (i, km, m)).collect();
        params.edits = hills.iter().map(|&(i, km, m)| stroke(i, Tool::Raise, km, m)).chain([stroke(places[6], Tool::Trees, 20.0, 1.0), stroke(places[7], Tool::Snow, 20.0, 1.0), stroke(places[8], Tool::Lake, 6.0, 1.0)])
            .chain((9..9 + Biome::PAINTED.len()).map(|k| Stroke { biome: Some(Biome::PAINTED[k - 9]), ..stroke(places[k], Tool::Biome, 60.0, 1.0) })).collect();
        let look = |w: &WorldSnapshot, t: &Terrain, cell: usize| {
            let p = mesh.positions[cell];
            inspect(w, t, [p.x, p.y, p.z].map(f64::from))
        };
        let (own, late) = (Terrain::new(&world), world.with_edits(params.edits.clone()));
        let again = own.again();
        let settled = pipeline.generate(params);
        let after = Terrain::new(&settled);
        let mut kept = Vec::new();
        for &(i, km, m) in &hills {
            let found = [look(&world, &own, i), look(&late, &again, i), look(&settled, &after, i)];
            let [before, at_once, then] = [0, 1, 2].map(|k| found[k].elevation_m);
            println!("{m} m over {km} km: {before} m, {at_once} m at once, then {then} m");
            assert!((at_once - before - m).abs() < 1.0, "{m} m over {km} km: {before} m, then {at_once} m");
            // Water carves the hills, and fills the hollows up to their brim.
            if m > 0.0 {
                kept.push((then - before) / m);
            } else {
                assert!(found[2].lake.is_some_and(|(level_m, _)| level_m < world.rivers.coast.ground_m(mesh, mesh.positions[i], i)), "{m} m over {km} km: {before} m, then {then} m");
            }
        }
        // A river that finds its way across a hill may take half of it, but not of all of them.
        assert!((0.6..1.4).contains(&(kept.iter().sum::<f32>() / kept.len() as f32)) && kept.iter().all(|k| (0.4..1.4).contains(k)), "{kept:?}");
        for (w, t) in [(&late, &again), (&settled, &after)] {
            assert!(look(w, t, places[6]).surface.is_some_and(|(s, _)| s.trees > 0.99));
            assert!(look(w, t, places[7]).surface.is_some_and(|(s, _)| s.permanent_snow));
            assert!(look(w, t, places[8]).lake.is_some(), "no lake");
            for (k, &biome) in Biome::PAINTED.iter().enumerate() {
                assert_eq!(look(w, t, places[9 + k]).biome, biome);
            }
        }
    }

    #[test]
    fn no_click_beats_the_highest_summit() {
        const LEVEL: u8 = 8;
        let mut params = WorldParams::default();
        params.tectonics.drift_myr = 120.0;
        let world = WorldPipeline::new().generate(params);
        let terrain = Terrain::new(&world);
        let tile = |face: u8, level: u8, x: u32, y: u32| Some(render_lod_tile_binary(&world, &terrain, face, level, x, y, RenderLayer::Elevation));
        let top = extreme(&world, &terrain, true, tile).unwrap();
        let h = &world.elevation.elevation_m;
        let mut cells: Vec<usize> = (0..h.len()).collect();
        cells.sort_unstable_by(|&a, &b| h[b].total_cmp(&h[a]));
        let mut clicked = f32::MIN;
        for &c in cells.iter().step_by(5).take(20) {
            let (face, u, v) = crate::terrain::face_of(world.mesh.positions[c]);
            let at = |p: f64| ((p + 1.0) * 0.5 * f64::from(1u32 << LEVEL)) as u32;
            let samples = sample_tile(&world, &terrain, &Noises::new(&world), face, LEVEL, at(u), at(v));
            let k = (0..samples.len()).max_by(|&a, &b| samples[a].elev_m.total_cmp(&samples[b].elev_m)).unwrap();
            let pixel = |t: u32, k: usize| t as i32 * (TILE_TEX_RES as i32 - 1) - 1 + k as i32;
            let dir = fine_pixel_dir(face, LEVEL, pixel(at(u), k % (TILE_TEX_RES + 2)), pixel(at(v), k / (TILE_TEX_RES + 2)));
            clicked = clicked.max(inspect(&world, &terrain, dir).elevation_m);
        }
        println!("highest summit {top:.0} m, highest click {clicked:.0} m, highest cell {:.0} m", h[cells[0]]);
        assert!(clicked <= top + 1.0, "a click finds {clicked} m, above {top} m");
        assert!((6500.0..9000.0).contains(&top), "highest summit: {top} m");
    }

    /// Elevation drawn at `dir`, as in a tile of `level`.
    fn drawn_elevation(world: &WorldSnapshot, terrain: &Terrain, noises: &Noises, dir: Vec3, level: u8) -> f32 {
        let pixel = 2.0 / (1u32 << level) as f32 * 0.7854 / 255.0;
        let flags = CoarseFlags::for_tile(level, pixel * 15.0, pixel);
        let near = world.mesh.nearest_cell(dir);
        let (node, near) =
            evaluate_coarse_node(world, dir, near, level, &flags, &noises.macro_, &noises.ridge, &noises.valley);
        lay_foundation(world, terrain, dir, [dir.x, dir.y, dir.z].map(f64::from), &node, near, &flags, noises, &Touch::default()).elev_m
    }

    #[test]
    fn rivers_flow_into_the_drawn_sea() {
        let mut params = WorldParams::default();
        params.mesh.subdivision = 6;
        let world = WorldPipeline::new().generate(params);
        let (terrain, noises) = (Terrain::new(&world), Noises::new(&world));
        let h = &world.elevation.elevation_m;
        // Dry & frozen rivers leave no trace on plains.
        let flows = |i: usize| world.rivers.discharge_m3s(i, 6371.0) > 5.0 && world.annual_climate.temperature_c[i] > -4.0;
        let (mut mouths, mut wet) = (0, 0);
        for i in 0..h.len() {
            let r = world.rivers.receiver[i] as usize;
            if h[i] > 0.0 && h[r] <= 0.0 && world.rivers.strahler[i] >= 2 && flows(i) {
                mouths += 1;
                // Fjords end near the center of the sea cell, other rivers on the shore.
                let sea = if world.rivers.fjord[i] {
                    let (a, b) = (world.mesh.positions[i], world.mesh.positions[r]);
                    (5..=10).any(|k| drawn_elevation(&world, &terrain, &noises, (a + (b - a) * (k as f32 / 10.0)).normalize(), 6) <= 0.0)
                } else {
                    // The silt of a delta goes a little further.
                    world.rivers.has_delta(i) || world.rivers.course(i).last().is_some_and(|&end| {
                        let end = world.rivers.drawn_at(&noises.valley, end, 1.0e4);
                        let (east, north) = end.tangent_basis();
                        (0..16).any(|k| {
                            let a = k as f32 * 0.3927;
                            let around = (end + (east * a.cos() + north * a.sin()) * (0.04 * world.mesh.avg_edge_rad)).normalize();
                            drawn_elevation(&world, &terrain, &noises, around, 9) <= 0.0
                        })
                    })
                };
                wet += sea as usize;
            }
        }
        assert!(mouths > 50, "Too few mouths: {mouths}");
        assert!(wet * 100 >= mouths * 95, "Only {wet} of {mouths} rivers meet the sea");
    }

    /// Rivers cut through the coast without moving it: no land of their own out at sea, no beach along their
    /// valleys, and the same water on both sides of the shoreline.
    #[test]
    fn river_mouths_blend_into_the_coast() {
        const LEVEL: u8 = 12;
        let world = WorldPipeline::new().generate(WorldParams::default());
        let (terrain, noises) = (Terrain::new(&world), Noises::new(&world));
        let (h, rivers) = (&world.elevation.elevation_m, &world.rivers);
        let ends = |i: &usize| h[*i] > 0.0 && h[rivers.receiver[*i] as usize] <= 0.0 && !rivers.fjord[*i] && !rivers.has_delta(*i) && world.annual_climate.temperature_c[*i] > 0.0;
        let mut mouths: Vec<usize> = (0..h.len()).filter(ends).filter(|&i| rivers.discharge_m3s(i, 6371.0) > 60.0).collect();
        mouths.sort_by(|&a, &b| rivers.discharge_m3s(b, 6371.0).total_cmp(&rivers.discharge_m3s(a, 6371.0)));
        let by = (mouths.len() / 24).max(1);
        let side = TILE_TEX_RES + 2;
        let pixel_m = 2.0 / (1u32 << LEVEL) as f32 / 255.0 * 0.7854 * 6.371e6;
        let (mut made, mut sea, mut sand, mut lost, mut meets, mut jumps) = (0, 0, 0, 0, 0, 0);
        for &i in mouths.iter().step_by(by) {
            let Some(&end) = rivers.course(i).last() else { continue };
            let end = rivers.drawn_at(&noises.valley, end, 1.0e4);
            let (face, u, v) = crate::terrain::face_of(end);
            let n = f64::from(1u32 << LEVEL);
            let (tx, ty) = (((u + 1.0) * 0.5 * n) as u32, ((v + 1.0) * 0.5 * n) as u32);
            let all = sample_tile(&world, &terrain, &noises, face, LEVEL, tx, ty);
            let span = TILE_TEX_RES as i32 - 1;
            // Distance to the closest sea, in pixels, by two sweeps
            let mut far: Vec<f32> = all.iter().map(|s| if s.elev_m <= 0.0 { 0.0 } else { 1.0e6 }).collect();
            for pass in [1i32, -1] {
                for k in 0..(side * side) as i32 {
                    let k = if pass > 0 { k } else { (side * side) as i32 - 1 - k };
                    let (x, y) = (k % side as i32, k / side as i32);
                    for (dx, dy, step) in [(-1, 0, 1.0), (0, -1, 1.0), (-1, -1, 1.414), (1, -1, 1.414f32)] {
                        let (a, b) = (x + pass * dx, y + pass * dy);
                        if (0..side as i32).contains(&a) && (0..side as i32).contains(&b) {
                            far[k as usize] = far[k as usize].min(far[(b * side as i32 + a) as usize] + step);
                        }
                    }
                }
            }
            for (k, s) in all.iter().enumerate() {
                let (x, y) = (k % side, k / side);
                if (x + y) % 7 == 0 && s.volcano.lift_m <= 0.0 {
                    let dir = pixel_dir(face, LEVEL, tx as i32 * span - 1 + x as i32, ty as i32 * span - 1 + y as i32);
                    if (dir - end).length() < 0.03 * world.mesh.avg_edge_rad && rivers.coast.ground_m(&world.mesh, dir, i) < -2.0 {
                        sea += 1;
                        made += (s.elev_m > 0.0) as usize;
                    }
                }
                if s.beach.share > 0.5 {
                    sand += 1;
                    let edge = x.min(y).min(side - 1 - x).min(side - 1 - y) as f32;
                    lost += (far[k] * pixel_m > 450.0 && edge * pixel_m > 450.0) as usize;
                }
                // Where the river meets the sea
                if x + 1 < side && s.water_kind == 0 {
                    let (a, b) = (s, &all[k + 1]);
                    let (a, b) = if a.elev_m > 0.0 { (a, b) } else { (b, a) };
                    if a.elev_m > 0.0 && b.elev_m <= 0.0 && a.river > 0.95 {
                        meets += 1;
                        jumps += ((a.fresh - b.fresh).abs() > 0.25) as usize;
                    }
                }
            }
        }
        println!("{made} of {sea} points of the sea are land, {lost} of {sand} points of sand are far from it, the water changes at once at {jumps} of {meets} points of the mouths");
        assert!(sea > 2000 && made * 1000 <= sea, "{made} of {sea} points of the sea are land");
        assert!(sand > 2000 && lost * 1000 <= sand, "{lost} of {sand} points of sand are far from the sea");
        assert!(meets > 100 && jumps * 10 <= meets, "the water changes at once at {jumps} of {meets} points");
    }

    /// The simulation ends rivers on the coast that maps show: both must be the same.
    #[test]
    fn rivers_know_the_drawn_coast() {
        let world = WorldPipeline::new().generate(WorldParams::default());
        let (terrain, noises) = (Terrain::new(&world), Noises::new(&world));
        let h = &world.elevation.elevation_m;
        let (mut points, mut wrong) = (0, 0);
        for i in (0..h.len()).filter(|&i| h[i] > 0.0 && world.mesh.neighbors_of(i).iter().any(|&nb| h[nb as usize] <= 0.0)).step_by(5) {
            for &nb in world.mesh.neighbors_of(i) {
                for k in 0..5 {
                    let dir = (world.mesh.positions[i] + (world.mesh.positions[nb as usize] - world.mesh.positions[i]) * (k as f32 / 5.0)).normalize();
                    // Rivers, lakes, deltas & volcanoes change the ground on purpose.
                    let near = world.mesh.nearest_cell(dir);
                    let r = world.rivers.sample(&world.mesh, &noises.valley, dir, near, 1e-5, 8.5e4);
                    if r.valley.max(r.channel).max(r.floodplain).max(r.built) > 0.0 || terrain.volcanoes.sample(&noises.macro_, dir, near, 8.5e4).lift_m != 0.0 {
                        continue;
                    }
                    points += 1;
                    let sea = world.rivers.coast.ground_m(&world.mesh, dir, near) <= 0.0;
                    wrong += (sea != (drawn_elevation(&world, &terrain, &noises, dir, 9) <= 0.0)) as usize;
                }
            }
        }
        println!("{wrong} of {points} points on the wrong side of the coast");
        assert!(points > 5000 && wrong * 200 <= points, "{wrong} of {points}");
    }

    /// Height of the ground above the closest water, at growing distances from it.
    #[test]
    fn shores_rise_gently() {
        const LEVEL: u8 = 13;
        const BINS_M: [f32; 6] = [15.0, 40.0, 80.0, 160.0, 320.0, 560.0];
        let world = WorldPipeline::new().generate(WorldParams::default());
        let (terrain, noises) = (Terrain::new(&world), Noises::new(&world));
        let h = &world.elevation.elevation_m;
        let pos = &world.mesh.positions;
        let radius_m = world.params.planet.radius_km * 1000.0;
        let near = |i: usize| world.mesh.neighbors_of(i).iter().map(|&n| n as usize);
        let spread = |all: Vec<Vec3>| -> Vec<Vec3> { let by = (all.len() / 20).max(1); all.into_iter().step_by(by).take(20).collect() };
        let coasts = (0..h.len()).filter(|&i| h[i] > 0.0).filter_map(|i| near(i).find(|&n| h[n] < 0.0).map(|n| (i, n))).collect::<Vec<_>>();
        // More places than elsewhere: a single cliff among 20 of them would look like a rule.
        let by = (coasts.len() / 60).max(1);
        let coasts: Vec<Vec3> = coasts.iter().step_by(by).map(|&(a, b)| {
            let (mut land, mut sea) = (0.0f32, 1.0f32);
            for _ in 0..14 {
                let mid = 0.5 * (land + sea);
                if drawn_elevation(&world, &terrain, &noises, (pos[a] + (pos[b] - pos[a]) * mid).normalize(), 12) > 0.0 { land = mid } else { sea = mid }
            }
            (pos[a] + (pos[b] - pos[a]) * land).normalize()
        }).collect();
        let rivers = spread((0..h.len()).filter(|&i| h[i] > 0.0 && world.rivers.strahler[i] >= 3).map(|i| pos[i]).collect());
        // Banks of the lakes of the simulation: walk from the middle of the lake to the first dry point
        let mut found = Vec::new();
        for i in (0..h.len()).filter(|&i| h[i] > 0.0 && world.lakes.lake_at(i).is_some()).step_by(7) {
            let wet = |d: Vec3| world.lakes.sample(&world.mesh, &noises.macro_, d, world.mesh.nearest_cell(d), 1e6).is_some_and(|l| l.water);
            if wet(pos[i]) {
                let to = pos[near(i).next().unwrap()];
                if let Some(d) = (1..400).map(|k| (pos[i] + (to - pos[i]) * (k as f32 / 200.0)).normalize()).find(|&d| !wet(d)) { found.push(d); }
            }
        }
        let lakes = spread(found);
        for (name, places) in [("sea", coasts), ("lakes", lakes), ("rivers", rivers)] {
            let mut rises = vec![Vec::new(); BINS_M.len()];
            let mut depths = vec![Vec::new(); BINS_M.len()];
            let (mut walls, mut banks) = (0usize, 0usize);
            for dir in &places {
                let (face, u, v) = crate::terrain::face_of(*dir);
                let n = f64::from(1u32 << LEVEL);
                let (tx, ty) = (((u + 1.0) * 0.5 * n) as u32, ((v + 1.0) * 0.5 * n) as u32);
                let all = sample_tile(&world, &terrain, &noises, face, LEVEL, tx, ty);
                let side = TILE_TEX_RES + 2;
                let pixel_m = 2.0 / (1u32 << LEVEL) as f32 / 255.0 * 0.7854 * radius_m;
                let wet = |s: &SampledPoint| match name { "sea" => s.elev_m <= 0.0, "lakes" => s.water_kind != 0, _ => s.river > 0.5 };
                let water: Vec<(i32, i32, f32)> = (0..side * side).step_by(1).filter(|&k| wet(&all[k]))
                    .filter(|&k| { let (x, y) = (k % side, k / side); x > 0 && y > 0 && x + 1 < side && y + 1 < side && [k - 1, k + 1, k - side, k + side].iter().any(|&q| !wet(&all[q])) })
                    .map(|k| ((k % side) as i32, (k / side) as i32, all[k].elev_m.max(0.0))).collect();
                let closest: Vec<Option<(i32, f32)>> = (0..side * side).into_par_iter().step_by(23).map(|k| {
                    let (x, y) = ((k % side) as i32, (k / side) as i32);
                    water.iter().map(|&(a, b, z)| ((a - x) * (a - x) + (b - y) * (b - y), z)).min_by(|a, b| a.0.cmp(&b.0))
                }).collect();
                for (k, found) in closest.into_iter().enumerate().map(|(n, c)| (n * 23, c)) {
                    let Some((d2, level)) = found else { continue };
                    let away = (d2 as f32).sqrt() * pixel_m;
                    let Some(bin) = BINS_M.iter().position(|&b| (away / b - 1.0).abs() < 0.25) else { continue };
                    if wet(&all[k]) { depths[bin].push(level.max(0.0) - all[k].elev_m); continue }
                    if name != "sea" && all[k].elev_m <= 0.0 { continue }
                    rises[bin].push(all[k].elev_m - level);
                    if bin == 2 { banks += 1; walls += (all[k].elev_m - level > 40.0) as usize; }
                }
            }
            assert!(walls * 100 <= banks * 4, "{name}: {walls} of {banks} banks are walls");
            println!("{name}: {} places, {:.1}% of the banks stand 40 m high within 80 m", places.len(), 100.0 * walls as f32 / banks.max(1) as f32);
            for (k, b) in BINS_M.iter().enumerate() {
                let q = |v: &mut Vec<f32>, t: f32| { v.sort_by(f32::total_cmp); if v.is_empty() { f32::NAN } else { v[((v.len() - 1) as f32 * t) as usize] } };
                let (r, d) = (&mut rises[k], &mut depths[k]);
                println!("  {b:4.0} m: rise 50% {:6.1} 75% {:6.1} 90% {:6.1} 98% {:6.1} | depth 50% {:6.1} 90% {:6.1}  ({})", q(r, 0.5), q(r, 0.75), q(r, 0.9), q(r, 0.98), q(d, 0.5), q(d, 0.9), r.len());
            }
        }
    }

    /// Tiles of different levels lie side by side: they must agree on where the land ends & how high.
    #[test]
    fn sea_cliffs_stand_at_the_same_place_at_every_level() {
        let found = on_seeds(7, |world, terrain, noises| {
            let h = &world.elevation.elevation_m;
            let radius_m = world.params.planet.radius_km * 1000.0;
            let ground = |face: u8, level: u8, x0: i32, y0: i32, side: usize| ground_square(world, terrain, noises, face, level, x0, y0, side);
            let drawn = |dir: Vec3, level: u8| -> SampledPoint {
                let (face, u, v) = crate::terrain::face_of(dir);
                let size = f64::from((1i32 << level) * (TILE_TEX_RES as i32 - 1));
                let (x, y) = (((u + 1.0) * 0.5 * size).round() as i32, ((v + 1.0) * 0.5 * size).round() as i32);
                let grid = CoarseGrid::new(world, noises, face, level, x - 1, y - 1, 3);
                let e = terrain.sample(face, level, x - 1, y - 1, 3, radius_m, &ground);
                let mut all: Vec<SampledPoint> = (0..9usize)
                    .map(|k| {
                        let (x, y) = (x - 1 + (k % 3) as i32, y - 1 + (k / 3) as i32);
                        let d = pixel_dir(face, level, x, y);
                        evaluate_point_fast(world, terrain, d, &grid.node(&grid.line(y), x), world.mesh.nearest_cell(d), level, &grid.flags, noises, e[k], 0.0, fine_pixel_dir(face, level, x, y), true)
                    })
                    .collect();
                cut_cliffs(&noises.micro, &mut all, 3, grid.flags.pixel_rad * radius_m, radius_m, &|i, j| fine_pixel_dir(face, level, x - 1 + i as i32, y - 1 + j as i32));
                all[4]
            };
            let coasts: Vec<(usize, usize)> = (0..h.len())
                .filter(|&i| h[i] > 60.0)
                .filter_map(|i| world.mesh.neighbors_of(i).iter().map(|&n| n as usize).find(|&n| h[n] < 0.0).map(|n| (i, n)))
                .collect();
            let (mut points, mut apart, mut worst, mut walls) = (0, 0, 0.0f32, 0);
            for &(a, b) in coasts.iter().step_by((coasts.len() / 7).max(1)) {
                let (a, b) = (world.mesh.positions[a], world.mesh.positions[b]);
                // Shoreline between both, then points every 20 m around it
                let (mut land, mut sea) = (0.0f32, 1.0f32);
                for _ in 0..13 {
                    let mid = 0.5 * (land + sea);
                    if drawn((a + (b - a) * mid).normalize(), 12).elev_m > 0.0 { land = mid } else { sea = mid }
                }
                let step = 20.0 / radius_m / (b - a).length();
                for k in -6..30 {
                    let p = (a + (b - a) * (land - k as f32 * step)).normalize();
                    let fine = drawn(p, 14);
                    walls += (fine.form.cliff > 0.5) as usize;
                    for level in [10u8, 12] {
                        let other = drawn(p, level);
                        let gap = (other.elev_m.max(0.0) - fine.elev_m.max(0.0)).abs();
                        points += 1;
                        apart += (gap > 12.0) as usize;
                        if gap > worst {
                            worst = gap;
                            println!("level {level}, {} m from the shore: {:.0} m vs {:.0} m, cliff {:.2} vs {:.2}, river {:.2} vs {:.2}", k * 20, other.elev_m, fine.elev_m, other.form.cliff, fine.form.cliff, other.riparian, fine.riparian);
                        }
                    }
                }
            }
            (points, apart, walls)
        });
        println!("Points of coasts, those that differ by more than 12 m, and points on cliffs: {found:?}");
        let (points, apart, walls) = found.iter().fold((0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2));
        assert!(walls > 10, "Only {walls} points on cliffs");
        assert!(apart * 40 <= points, "{apart} of {points} points differ");
    }

    /// About a third of the shores of the Earth are sandy. None of them bears a tree.
    #[test]
    fn beaches_line_some_shores_and_bear_no_tree() {
        const LEVEL: u8 = 14;
        // One world alone says little: from a seed to another, 31 to 51 % of the shores are beaches.
        let found = on_seeds(7, |world, terrain, noises| {
            let (h, pos) = (&world.elevation.elevation_m, &world.mesh.positions);
            let coasts: Vec<(usize, usize)> = (0..h.len())
                .filter(|&i| h[i] > 0.0 && world.annual_climate.temperature_c[i] > -6.0)
                .filter_map(|i| world.mesh.neighbors_of(i).iter().map(|&n| n as usize).find(|&n| h[n] < 0.0).map(|n| (i, n)))
                .collect();
            let side = TILE_TEX_RES + 2;
            let (mut shore, mut sandy, mut stony, mut on_beach, mut behind) = (0usize, 0usize, 0usize, 0usize, 0usize);
            for &(a, b) in coasts.iter().step_by((coasts.len() / 50).max(1)) {
                let (mut land, mut sea) = (0.0f32, 1.0f32);
                for _ in 0..14 {
                    let mid = 0.5 * (land + sea);
                    if drawn_elevation(world, terrain, noises, (pos[a] + (pos[b] - pos[a]) * mid).normalize(), 12) > 0.0 { land = mid } else { sea = mid }
                }
                let dir = (pos[a] + (pos[b] - pos[a]) * land).normalize();
                let (face, u, v) = crate::terrain::face_of(dir);
                let n = f64::from(1u32 << LEVEL);
                let (tx, ty) = (((u + 1.0) * 0.5 * n) as u32, ((v + 1.0) * 0.5 * n) as u32);
                let all = sample_tile(world, terrain, noises, face, LEVEL, tx, ty);
                let (mut edge, mut beach) = (0usize, 0usize);
                for k in (side..all.len() - side).filter(|&k| k % side > 0 && k % side < side - 1) {
                    let s = &all[k];
                    if s.elev_m <= 0.0 || ![k - 1, k + 1, k - side, k + side].iter().any(|&q| all[q].elev_m <= 0.0) {
                        continue;
                    }
                    edge += 1;
                    beach += (s.beach.share > 0.5) as usize;
                    stony += (s.beach.share > 0.5 && s.beach.shingle > 0.5) as usize;
                }
                (shore, sandy) = (shore + edge, sandy + beach);
                if beach == 0 {
                    continue;
                }
                let widest = all.iter().map(|s| s.coast.beach_m).fold(0.0, f32::max);
                let s = all.iter().find(|s| s.beach.share > 0.5).unwrap();
                println!("lat {:.5} lon {:.5}: {:.0} m wide, {:.0} deg C, shingle {:.1}, lava {:.1}, bold {:.1}, {} %", dir.y.asin().to_degrees(), dir.z.atan2(dir.x).to_degrees(), widest, s.temp_c, s.beach.shingle, s.coast.lava, s.coast.bold, 100 * beach / edge);
                // Plants of the tile, as sent to the browser: the payload ends with their number by kind & the plants.
                let bytes = render_lod_tile_binary(world, terrain, face, LEVEL, tx, ty, RenderLayer::Physical);
                let start = 2 * TILE_MESH_RES * TILE_MESH_RES * 4 + TILE_TEX_RES * TILE_TEX_RES * (4 + light::BYTES + SHORE_BYTES) + 16 + ROCK_TEX_RES * ROCK_TEX_RES * 4;
                for it in bytes[start + 40 * 4..].chunks_exact(16) {
                    // Past the plants come blocks, boulders & columns.
                    if (35..=37).contains(&it[8]) {
                        continue;
                    }
                    let at = |k: usize| (f32::from(u16::from_le_bytes([it[k], it[k + 1]])) / 65535.0 * (TILE_TEX_RES - 1) as f32).round() as usize + 1;
                    let s = &all[at(2) * side + at(0)];
                    on_beach += (s.beach.share > 0.3) as usize;
                    behind += (s.beach.share <= 0.3) as usize;
                }
            }
            [shore, sandy, stony, on_beach, behind]
        });
        let [shore, sandy, stony, on_beach, behind] = [0, 1, 2, 3, 4].map(|k| found.iter().map(|f| f[k]).sum::<usize>());
        println!("{} % of {shore} points of the shore are beaches, {} % of these of shingle; {on_beach} plants on them, {behind} behind", 100 * sandy / shore, 100 * stony / sandy.max(1));
        assert!((20..=50).contains(&(100 * sandy / shore)), "{sandy} of {shore}");
        assert!(on_beach == 0 && behind > 1000, "{on_beach} plants on beaches, {behind} elsewhere");
    }

    #[test]
    fn bench_lod_tiles_default_world() {
        let mut pipe = WorldPipeline::new();
        let params = WorldParams::default(); // subdivision 7
        let world = pipe.generate(params);
        let terrain = Terrain::new(&world);
        for &(face, level, x, y) in &[
            (0, 0, 0, 0),
            (0, 4, 8, 8),
            (0, 8, 128, 128),
            (0, 12, 2048, 2048),
            (0, 16, 32768, 32768),
        ] {
            let t0 = std::time::Instant::now();
            let _ = render_lod_tile_binary(&world, &terrain, face, level, x, y, RenderLayer::Physical);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            println!("LoD {level:2} tile ({face},{x},{y}): {ms:.2} ms");
        }
    }
}
