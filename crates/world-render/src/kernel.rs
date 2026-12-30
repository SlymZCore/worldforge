//! What runs on the graphics card: the very functions that the processor uses, one point at a time.
//! `world-kernel` compiles this file for it; `gpu.rs` fills the jobs & launches them.
use super::*;
use crate::flora::{self, CoverGrid, Item, Node, Spot};
use crate::light::{self, Heights};
use crate::terrain::card::{self, Reading, Slope};
use crate::terrain::{Field, Key};
use crate::woods::{has_lay, lay_at, Lay};

/// Square of ground to work out, first every other pixel, then all of them.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GroundJob {
    pub(super) world: *const WorldSnapshot,
    pub(super) terrain: *const Terrain,
    pub(super) noises: *const Noises,
    pub(super) grid: *const CoarseGrid,
    pub(super) sparse: *mut Ground,
    pub(super) dense: *mut Ground,
    pub(super) face: i32,
    pub(super) level: i32,
    pub(super) sx: i32,
    pub(super) sy: i32,
    pub(super) half: i32,
    pub(super) x0: i32,
    pub(super) y0: i32,
    pub(super) side: i32,
    pub(super) rough: i32,
    /// A cell close to the square
    pub(super) hint: u32,
}

/// Where each part of a tile starts in its bytes.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Parts {
    pub ground: usize,
    pub corners: usize,
    pub rocks: usize,
    pub kinds: usize,
    pub light: usize,
    pub space: usize,
    pub shore: usize,
    pub tops: usize,
    pub end: usize,
}

#[repr(C)]
pub struct TileJob {
    pub(super) ground: GroundJob,
    pub(super) reading: Reading,
    pub(super) heights: Heights,
    pub(super) eroded: *mut Eroded,
    pub(super) samples: *mut SampledPoint,
    pub(super) above: *mut f32,
    pub(super) pixel_m: f32,
    pub(super) radius_m: f32,
    // Relief around, as woods see it
    pub(super) window: Window,
    pub(super) land_reading: Reading,
    /// Ground before erosion in the first field of that reading
    pub(super) land_base: *const f32,
    pub(super) land_heights: *mut f32,
    pub(super) lays: *mut Lay,
    pub(super) land_pixel_m: f32,
    pub(super) nodes: *mut Node,
    pub(super) spots: *mut Spot,
    pub(super) cover: CoverGrid,
    pub(super) canvas: Canvas<'static>,
    pub(super) rocks: *mut [u8; 4],
    pub(super) items: *mut Option<Item>,
    pub(super) patches: [(u32, u32); 2],
    pub(super) out: *mut u8,
    pub(super) parts: Parts,
}

/// Relief of a window around a tile, see `light`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OutlookJob {
    pub(super) ground: GroundJob,
    /// One more pixel all around
    pub(super) reading: Reading,
    pub(super) heights: *mut f32,
}

#[repr(C)]
pub struct SizesJob {
    pub(super) out: *mut usize,
}
pub(super) const SIZES: [usize; 12] = {
    use std::mem::{offset_of, size_of};
    [
        size_of::<WorldSnapshot>(), size_of::<Terrain>(), size_of::<Noises>(), size_of::<CoarseGrid>(), size_of::<CoarseNode>(), size_of::<Ground>(),
        size_of::<SampledPoint>(), size_of::<TileJob>(), size_of::<Slope>(), size_of::<Option<Item>>(), offset_of!(TileJob, cover), offset_of!(Terrain, table),
    ]
};

/// Altitudes on which rills are traced, at some points of the course of rivers.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PointsJob {
    pub(super) world: *const WorldSnapshot,
    pub(super) terrain: *const Terrain,
    pub(super) noises: *const Noises,
    pub(super) points: *const Vec3,
    pub(super) out: *mut f32,
    pub(super) fields: *const (Key, *const Field),
    pub(super) count: i32,
}

const PAD: usize = TILE_TEX_RES + 2;

macro_rules! entries {
    ($($(#[$doc:meta])* fn $name:ident($job:ident: &$kind:ty, $k:ident: usize) $body:block)*) => {
        $($(#[$doc])*
        /// # Safety
        /// The job points to valid data, with room for all results.
        #[cfg_attr(feature = "kernel", no_mangle)]
        #[allow(improper_ctypes_definitions, private_interfaces)]
        pub unsafe extern "C" fn $name($job: &$kind, k: i32) {
            let $k = k as usize;
            $body
        })*
    };
}

entries! {
    fn wf_nodes(job: &GroundJob, k: usize) {
        let (g, n, world) = (&*job.grid, &*job.noises, &*job.world);
        let (x, y) = ((g.x0 + (k % g.res) as i32) * g.stride, (g.y0 + (k / g.res) as i32) * g.stride);
        let (node, near) = evaluate_coarse_node(world, pixel_dir(job.face as u8, job.level as u8, x, y), job.hint as usize, job.level as u8, &g.flags, &n.macro_, &n.ridge, &n.valley);
        *(g.nodes.as_ptr() as *mut CoarseNode).add(k) = node;
        *(g.near.as_ptr() as *mut u32).add(k) = near as u32;
    }
    fn wf_ground(job: &GroundJob, k: usize) {
        let (x, y) = ((job.sx + k as i32 % job.half) * 2, (job.sy + k as i32 / job.half) * 2);
        let (face, level, world) = (job.face as u8, job.level as u8, &*job.world);
        let (c, near) = (*job.grid).at(x, y);
        let hint = world.mesh.nearest_cell_from(pixel_dir(face, level, x, y), near);
        *job.sparse.add(k) = sparse_ground(world, &*job.terrain, &*job.noises, &(*job.grid).flags, face, level, x, y, &c, hint);
    }
    fn wf_dense(job: &GroundJob, k: usize) {
        let side = job.side as usize;
        let sparse = std::slice::from_raw_parts(job.sparse, (job.half * job.half) as usize);
        *job.dense.add(k) = dense_ground(&*job.noises, &(*job.grid).flags, sparse, (job.sx, job.sy, job.half as usize), job.face as u8, job.level as u8, job.x0 + (k % side) as i32, job.y0 + (k / side) as i32, job.rough != 0);
    }
    /// Sizes that host & card must agree on
    fn wf_sizes(job: &SizesJob, k: usize) { *job.out.add(k) = SIZES[k]; }
    fn wf_start(job: &Slope, k: usize) { card::start(job, k) }
    fn wf_beds(job: &Slope, k: usize) { card::rocks(job, k) }
    fn wf_slopes(job: &Slope, k: usize) { card::slopes(job, k) }
    fn wf_water(job: &Slope, k: usize) { card::water(job, k) }
    fn wf_falls(job: &Slope, k: usize) { card::falls(job, k) }
    fn wf_trim(job: &Slope, k: usize) { card::trim(job, k) }

    fn wf_samples(job: &TileJob, k: usize) {
        let g = &job.ground;
        let (face, level, world, (i, j)) = (g.face as u8, g.level as u8, &*g.world, (k % PAD, k / PAD));
        let (x, y) = (g.x0 + i as i32, g.y0 + j as i32);
        let (c, near) = (*g.grid).at(x, y);
        let hint = world.mesh.nearest_cell_from(pixel_dir(face, level, x, y), near);
        let eroded = std::slice::from_raw_parts(job.eroded, PAD * PAD);
        let s = sample_at(world, &*g.terrain, &*g.noises, &(*g.grid).flags, eroded, face, level, (x, y), (i, j), &c, hint, job.pixel_m);
        *job.above.add(k) = s.coast.above_m;
        *job.samples.add(k) = s;
    }
    fn wf_relief(job: &TileJob, k: usize) { *job.eroded.add(k) = card::relief_at(&job.reading, k); }
    fn wf_cliffs(job: &TileJob, k: usize) {
        let (g, (i, j)) = (&job.ground, (k % PAD, k / PAD));
        let above = std::slice::from_raw_parts(job.above, PAD * PAD);
        cut_cliff(&(*g.noises).micro, &mut *job.samples.add(k), above, (i, j), (PAD, PAD), job.pixel_m, job.radius_m, || fine_pixel_dir(g.face as u8, g.level as u8, g.x0 + i as i32, g.y0 + j as i32));
    }
    fn wf_land(job: &TileJob, k: usize) {
        let r = &job.land_reading;
        let (x, y) = (r.x0 + (k as i32) % r.side, r.y0 + (k as i32) / r.side);
        let Some(at) = card::place_in(&(*r.fields).0, x, y) else { return world_core::missing(1 << 62) };
        *job.land_heights.add(k) = (card::relief_at(r, k).relief_m + *job.land_base.add(at)).max(0.0);
    }
    fn wf_lays(job: &TileJob, k: usize) {
        let w = &job.window;
        let (x, y) = (k % w.side, k / w.side);
        let heights = std::slice::from_raw_parts(job.land_heights, w.side * w.side);
        *job.lays.add(k) = if has_lay(w, x, y) { lay_at(w, heights, job.land_pixel_m, &|x, y| pixel_dir(job.ground.face as u8, w.level, x, y), x, y) } else { Lay::default() };
    }
    fn wf_plants(job: &TileJob, k: usize) {
        let g = &job.ground;
        let side = PAD.div_ceil(flora::STRIDE) + 1;
        let (x, y) = (((k % side) * flora::STRIDE).min(PAD - 1), ((k / side) * flora::STRIDE).min(PAD - 1));
        let dir = pixel_dir(g.face as u8, g.level as u8, g.x0 + x as i32, g.y0 + y as i32);
        *job.nodes.add(k) = Node::new(&*job.samples.add(y * PAD + x), |s| plants_climate(&*g.world, dir, s));
    }
    fn wf_spots(job: &TileJob, k: usize) {
        let (g, s, (x, y)) = (&job.ground, &*job.samples.add(k), (k % PAD, k / PAD));
        *job.spots.add(k) = if s.elev_m <= 0.0 { Spot::default() } else {
            job.cover.spot(&(*g.noises).valley, s, fine_pixel_dir(g.face as u8, g.level as u8, g.x0 + x as i32, g.y0 + y as i32), (x, y), job.radius_m, job.pixel_m)
        };
    }
    fn wf_paint(job: &TileJob, k: usize) {
        let p = job.canvas.pixel(k % TILE_TEX_RES, k / TILE_TEX_RES);
        let put = |at: usize, v: &[u8]| for (i, b) in v.iter().enumerate() { *job.out.add(at + i) = *b; };
        put(job.parts.ground + 3 * k, &p.ground);
        if job.parts.kinds > 0 {
            *job.rocks.add(k) = p.rock;
            put(job.parts.kinds + k, &[p.kind]);
            put(job.parts.shore + SHORE_BYTES * k, &p.shore);
        }
        if job.parts.space > 0 {
            put(job.parts.space + 3 * k, &p.space);
        }
    }
    fn wf_heights(job: &PointsJob, k: usize) {
        let (world, n) = (&*job.world, &*job.noises);
        let dir = world.rivers.drawn_at(&n.valley, *job.points.add(k), RILL_NYQUIST);
        *job.out.add(k) = rill_ground(world, &*job.terrain, n, dir, |face, x, y| card::relief_among(job.fields, job.count as usize, face, RILL_GROUND, x, y));
    }
    fn wf_outlook(job: &OutlookJob, k: usize) {
        let (g, r) = (&job.ground, &job.reading);
        let (face, level, world) = (g.face as u8, g.level as u8, &*g.world);
        let (x, y) = (g.x0 + k as i32 % g.side, g.y0 + k as i32 / g.side);
        let (c, near) = (*g.grid).at(x, y);
        let hint = world.mesh.nearest_cell_from(pixel_dir(face, level, x, y), near);
        let flags = &(*g.grid).flags;
        let pixel_m = flags.pixel_rad * world.params.planet.radius_km * 1000.0;
        *job.heights.add(k) = outlook_at(world, &*g.terrain, &*g.noises, flags, face, level, (x, y), &c, hint, pixel_m, |x, y| card::relief_at(r, ((y - r.y0) * r.side + x - r.x0) as usize));
    }
    fn wf_light(job: &TileJob, k: usize) {
        let samples = std::slice::from_raw_parts(job.samples, PAD * PAD);
        let light = light_at(&job.heights, samples, &job.canvas, (k % TILE_TEX_RES, k / TILE_TEX_RES), job.pixel_m, job.radius_m);
        *(job.out.add(job.parts.light + light::BYTES * k) as *mut [u8; light::BYTES]) = light;
    }
    /// Mesh, then rocks at half size
    fn wf_mesh(job: &TileJob, k: usize) {
        const MESH: usize = TILE_MESH_RES * TILE_MESH_RES;
        let word = |at: usize, v: [u8; 4]| *(job.out.add(at) as *mut [u8; 4]) = v;
        if k < MESH {
            let [height, top] = mesh_point(std::slice::from_raw_parts(job.samples, PAD * PAD), (k % TILE_MESH_RES, k / TILE_MESH_RES), job.canvas.layer);
            word(4 * k, height.to_le_bytes());
            word(job.parts.tops + 4 * k, top.to_le_bytes());
        } else if k < MESH + 4 {
            let c = k - MESH;
            let (x, y) = ([1, TILE_TEX_RES][c & 1], [1, TILE_TEX_RES][c >> 1]);
            word(job.parts.corners + 4 * c, (*job.samples.add(y * PAD + x)).rock.bedding().to_le_bytes());
        } else if job.parts.rocks > 0 && k - MESH - 4 < ROCK_TEX_RES * ROCK_TEX_RES {
            let c = k - MESH - 4;
            let at = 2 * ((c / ROCK_TEX_RES) * TILE_TEX_RES + c % ROCK_TEX_RES);
            let four = [at, at + 1, at + TILE_TEX_RES, at + TILE_TEX_RES + 1].map(|k| *job.rocks.add(k));
            word(job.parts.rocks + 4 * c, [0, 1, 2, 3].map(|k| (four.iter().map(|c| u32::from(c[k])).sum::<u32>() / 4) as u8));
        }
    }
    fn wf_grow(job: &TileJob, k: usize) {
        let [(salt, n), (salt2, n2)] = job.patches;
        let (salt, n, at) = if k < (n * n) as usize { (salt, n, k as u32) } else { (salt2, n2, k as u32 - n * n) };
        let samples = std::slice::from_raw_parts(job.samples, PAD * PAD);
        let heights = std::slice::from_raw_parts(job.out as *const f32, TILE_MESH_RES * TILE_MESH_RES);
        let c = &job.canvas;
        *job.items.add(k) = flora::grow(c.level, &job.cover, samples, PAD, heights, job.pixel_m, (c.face, c.tx, c.ty), salt, n, at);
    }
}

/// The kernels, in the order of [`NAMES`].
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum K { nodes, ground, dense, start, beds, slopes, water, falls, trim, relief, samples, cliffs, land, lays, plants, spots, paint, outlook, light, mesh, grow, heights, sizes }
pub const NAMES: [&str; 23] = ["nodes", "ground", "dense", "start", "beds", "slopes", "water", "falls", "trim", "relief", "samples", "cliffs", "land", "lays", "plants", "spots", "paint", "outlook", "light", "mesh", "grow", "heights", "sizes"];
