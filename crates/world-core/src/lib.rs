pub mod hand;
pub mod lanes;
pub mod math;
pub mod noise;
#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
mod noise_simd;
pub mod params;
pub mod rng;
pub mod rock;
pub mod sketch;
pub mod sphere;
pub mod state;
pub mod stratigraphy;
pub mod surface;

pub use hand::{Hand, Stroke, Tool, Touch};
pub use math::Vec3;
pub use params::{AtmosphereParams, PresetInfo, WorldParams};
pub use rock::{Rock, RockFamily, RockTables, Suite, SUITES};
pub use rng::{Rng64, WorldSeed};
pub use sketch::{Sketch, Zone};
pub use sphere::SphereMesh;
pub use state::{
    AtmoOceanState, BoundaryType, ClimateState, ElevationState,
    ErosionTraces, HydroState, Landform, PlumeVolcano, StageTiming, TectonicState, WindZone, WorldStats, YearCycle,
};
pub use surface::{Biome, Koppen, Permafrost, Soil, Surface};

#[cfg(feature = "kernel")]
extern "C" {
    fn wf_missing(key: u64);
}
/// Tells that the card lacks something that this point needs.
#[cfg(feature = "kernel")]
pub fn missing(key: u64) {
    unsafe { wf_missing(key) }
}
#[cfg(not(feature = "kernel"))]
pub fn missing(_: u64) {}
