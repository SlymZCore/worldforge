mod beach;
#[cfg(not(feature = "kernel"))]
pub mod blocks;
pub mod flat_map;
mod geology;
mod light;
pub mod globe;
pub mod lod;
mod mantle;
mod micro;
pub mod palette;
mod satellite;
pub mod section;
mod flora;
mod strata;
pub mod terrain;
mod volcanoes;
mod woods;

pub use flat_map::{render_flat_map_png, Projection};
pub use globe::{compute_vertex_colors, compute_vertex_heights};
pub use lod::{extreme, inspect, render_lod_tile_binary, TILE_MESH_RES, TILE_TEX_RES};
pub use palette::RenderLayer;
pub use terrain::Terrain;
