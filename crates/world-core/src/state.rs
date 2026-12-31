use crate::math::Vec3;
use serde::{Deserialize, Serialize};

/// Classification of active tectonic plate boundaries (Phase 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum BoundaryType {
    None = 0,
    SubductionOceanic = 1,
    SubductionContinental = 2,
    Collision = 3,
    MidOceanRidge = 4,
    ContinentalRift = 5,
    Transform = 6,
}

impl BoundaryType {
    pub fn label_fr(self) -> &'static str {
        match self {
            BoundaryType::None => "Intraplaque (Craton / Bassin)",
            BoundaryType::SubductionOceanic => "Subduction océan-océan (Fosse & Arc)",
            BoundaryType::SubductionContinental => "Subduction océan-continent (Cordillère)",
            BoundaryType::Collision => "Collision continentale (Orogenèse alpine)",
            BoundaryType::MidOceanRidge => "Dorsale médio-océanique (Divergence)",
            BoundaryType::ContinentalRift => "Rift continental (Divergence)",
            BoundaryType::Transform => "Faille transformante (Décrochement)",
        }
    }
}

/// Volcano or lava plateau built by a mantle plume, carried by its plate ever since.
#[derive(Clone, Copy, Debug)]
pub struct PlumeVolcano {
    pub pos: Vec3,
    pub plate: u16,
    pub plume: u16,
    pub continental: bool,
    /// Time since the first eruption (Ma).
    pub age_myr: f32,
    /// Time since the plume last fed it (Ma).
    pub idle_myr: f32,
    /// Lava erupted, about 3 for an ordinary volcano; strength of the plume for a plateau.
    pub volume: f32,
    /// Plateau of flood basalts, erupted when the head of the plume arrived.
    pub flood: bool,
}

impl PlumeVolcano {
    /// Height compared to an ordinary volcano: it grows as the cube root of the volume.
    pub fn size(&self) -> f32 {
        (self.volume / 2.5).cbrt().min(1.3)
    }

    /// Height it gives to the region around (m). At sea, the plate cools & sinks under it once the
    /// plume is gone, but the drowned mountain stays; on land, erosion wears it away.
    pub fn pedestal_m(&self) -> f32 {
        if self.continental {
            900.0 * self.size() * (-self.idle_myr / 25.0).exp()
        } else {
            4100.0 * self.size() * (0.50 + 0.50 * (-self.idle_myr / 9.0).exp())
        }
    }
}

/// Immutable Stage 1 output: spherical tectonic plates, kinematics, crust properties & hotspots.
#[derive(Clone, Debug)]
pub struct TectonicState {
    pub plate_id: Vec<u16>,
    /// `true` for continental crust, `false` for oceanic crust.
    pub is_continental: Vec<bool>,
    /// Crustal thickness in km (~7 km oceanic, ~35–70 km continental).
    pub crust_thickness_km: Vec<f32>,
    /// Crustal density in kg/m³ (~2750 continental, ~2950–3100 oceanic).
    pub crust_density: Vec<f32>,
    /// Crust age in Millions of Years (0–220 Ma oceanic, 200–3000 Ma continental).
    pub crust_age_myr: Vec<f32>,
    /// Normalized crust age proxy in `[0, 1]`.
    pub crust_age: Vec<f32>,
    /// Dominant active boundary regime affecting this cell.
    pub boundary_type: Vec<BoundaryType>,
    /// Signed boundary stress: > 0 convergent (orogeny), < 0 divergent (rift/ridge).
    pub boundary_stress: Vec<f32>,
    /// Tangential strike-slip shear magnitude `[0, 1.5]`.
    pub shear_stress: Vec<f32>,
    /// Subduction trench bathymetric depression in meters (<= 0).
    pub trench_depth_m: Vec<f32>,
    /// Orogenic / volcanic arc / rift-shoulder uplift in meters (>= 0).
    pub orogeny_lift_m: Vec<f32>,
    /// Eroded ancient orogens, plateaus & cratonic highlands accumulated over geological time (m).
    pub paleo_relief_m: Vec<f32>,
    /// Geodesic distance in km from the nearest orogenic thrust front (drives parallel folded mountain waves).
    pub belt_dist_km: Vec<f32>,
    /// Closest cell of the active plate boundary that shapes each cell, on the same plate
    /// (`u32::MAX` far from any boundary).
    pub boundary_cell: Vec<u32>,
    /// True on the plate that sinks into the mantle at that boundary.
    pub subducting: Vec<bool>,
    /// Volcanoes & lava plateaus built by mantle plumes, in meters (>= 0).
    pub hotspot_lift_m: Vec<f32>,
    /// Wide bulge of the crust above the hot mantle of a plume, in meters (>= 0).
    pub swell_m: Vec<f32>,
    /// Everything plumes have built so far, wherever plates carried it.
    pub plume_volcanoes: Vec<PlumeVolcano>,
    /// Distance to the drawn coast that the crust of each cell comes from, positive on land, in km on a planet of
    /// the size of the Earth; 0 where land & sea are free to change. Just below 0, a shoal that bears islets. Empty
    /// unless the world follows a sketch.
    pub shore_km: Vec<f32>,
    /// Local plate tangent velocity vector on the unit sphere.
    pub plate_velocity: Vec<Vec3>,
    /// Plate count used.
    pub plate_count: usize,
}

/// Immutable Stage 2 output: elevation in meters relative to sea level (`0.0`).
#[derive(Clone, Debug)]
pub struct ElevationState {
    /// Elevation in meters: roughly `[-9000, +8500]`.
    pub elevation_m: Vec<f32>,
    /// Normalized land elevation `[0, 1]` (0 for ocean).
    pub land_norm: Vec<f32>,
    /// Calibrated sea-level offset applied during stage.
    pub sea_level_offset_m: f32,
}

/// Immutable Stage 7 output: slope & flow accumulation (upstream cells) on the eroded relief.
#[derive(Clone, Debug)]
pub struct HydroState {
    pub slope: Vec<f32>,
    pub flow_acc: Vec<f32>,
    /// Mean water flow leaving each land cell, in m3/s.
    pub discharge_m3s: Vec<f32>,
    pub landform: Vec<Landform>,
}

/// Classification of dominant atmospheric circulation regime (Phase 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum WindZone {
    ItczDoldrums = 0,
    TradeWinds = 1,
    SubtropicalHigh = 2,
    Westerlies = 3,
    PolarFront = 4,
    PolarEasterlies = 5,
    Monsoon = 6,
}

impl WindZone {
    pub fn label_fr(self) -> &'static str {
        match self {
            WindZone::ItczDoldrums => "ZCIT / Pot-au-noir (Convection)",
            WindZone::TradeWinds => "Alizés (Cellule de Hadley)",
            WindZone::SubtropicalHigh => "Hautes pressions subtropicales",
            WindZone::Westerlies => "Vents d'ouest (Cellule de Ferrel)",
            WindZone::PolarFront => "Front polaire (Dépressions)",
            WindZone::PolarEasterlies => "Vents d'est polaires",
            WindZone::Monsoon => "Flux de mousson thermique",
        }
    }
}

/// Immutable Stage 4 output: Phase 2 surface pressure, geostrophic/Ekman winds,
/// orographic forcing, advected moisture & ocean thermal anomaly.
#[derive(Clone, Debug)]
pub struct AtmoOceanState {
    /// 3D tangent surface wind velocity vector on the unit sphere (in m/s).
    pub wind_vec: Vec<Vec3>,
    /// Surface wind speed magnitude in m/s.
    pub wind_speed_ms: Vec<f32>,
    /// Mean Sea-Level Pressure (MSLP) in hPa (typically ~980..1040 hPa).
    pub pressure_hpa: Vec<f32>,
    /// Dominant atmospheric circulation band/regime at this cell.
    pub wind_zone: Vec<WindZone>,
    /// ITCZ convective uplift weight in `[0, 1]`.
    pub itcz_weight: Vec<f32>,
    /// Signed orographic forcing in `[-1, +1]`: > 0 windward uplift/rain, < 0 leeward Foehn/rain shadow.
    pub orographic_precip: Vec<f32>,
    /// Advected atmospheric precipitation/moisture potential in `[0, 1]` from wind-driven moisture transport.
    pub advected_moisture: Vec<f32>,
    /// Wind-driven thermal advection anomaly in °C (warm/cold maritime air blown inland).
    pub wind_temp_advection_c: Vec<f32>,
    /// Heat brought by ocean currents in °C (positive = warm, negative = cold): that of the sea
    /// surface, carried inland by the wind.
    pub ocean_temp_anomaly_c: Vec<f32>,
    /// Low fog & stable dry air over cold currents and the coasts they chill, in `[0, 1]`.
    pub coastal_fog: Vec<f32>,
}

/// Surface climate, either for the displayed season (Stage 5) or averaged over the year (Stage 6).
#[derive(Clone, Debug)]
pub struct ClimateState {
    /// Surface temperature in °C.
    pub temperature_c: Vec<f32>,
    /// Precipitation / moisture index in `[0, 1]`.
    pub moisture: Vec<f32>,
    /// Gap between the warmest and the coldest season in °C: small at sea, large inland.
    /// Zero for the climate of a single season.
    pub thermal_range_c: Vec<f32>,
    /// Course of the year around those means. Empty for the climate of a single season.
    pub cycle: Vec<YearCycle>,
}

/// How temperature & rain are spread over the year, which climate classes depend on.
///
/// The year is cut into 12 months. The sun follows a sine, so months come in pairs that share the
/// same declination: each pair is stored once, from the southern to the northern solstice. The
/// last three pairs are thus the warm half of the year in the north, and the cold one in the south.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct YearCycle {
    /// Gap to the annual mean temperature (deg C).
    pub warmth_c: [f32; 6],
    /// Share of the yearly precipitation that falls in each of the two months of the pair.
    pub rain: [f32; 6],
}

impl YearCycle {
    /// Season phase (see `AtmosphereParams::season_phase`) in the middle of the months.
    pub const PHASES: [f32; 6] = [-0.965_926, -0.707_107, -0.258_819, 0.258_819, 0.707_107, 0.965_926];

    /// A year without seasons.
    pub const EVEN: Self = Self { warmth_c: [0.0; 6], rain: [1.0 / 12.0; 6] };

    /// Weighted mean of cycles (weights must add up to 1).
    #[inline]
    pub fn blend(parts: impl Iterator<Item = (Self, f32)>) -> Self {
        let mut out = Self::default();
        for (c, w) in parts {
            for k in 0..6 {
                out.warmth_c[k] += c.warmth_c[k] * w;
                out.rain[k] += c.rain[k] * w;
            }
        }
        out
    }
}

/// Yearly precipitation (mm) for a moisture index. Follows the usual biome limits: about 240 mm
/// at the edge of deserts, 800 mm for savannas, 1800 mm and more for rainforests.
#[inline]
pub fn precipitation_mm(moisture: f32) -> f32 {
    3600.0 * moisture.max(0.0).powf(1.9)
}

/// Marks left on the relief by erosion, used to draw landscapes finer than a cell.
#[derive(Clone, Debug)]
pub struct ErosionTraces {
    /// Share of the valleys reshaped by glaciers, in `[0, 1]`.
    pub glacial: Vec<f32>,
    /// Loose river sediment left on the ground (m).
    pub sediment_m: Vec<f32>,
}

/// Landscape built by water in a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Landform {
    None = 0,
    AlluvialPlain = 1,
    Delta = 2,
    SaltFlat = 3,
    GlacialValley = 4,
    Fjord = 5,
}

impl Landform {
    pub fn label_fr(self) -> Option<&'static str> {
        match self {
            Landform::None => None,
            Landform::AlluvialPlain => Some("Plaine alluviale"),
            Landform::Delta => Some("Delta"),
            Landform::SaltFlat => Some("Désert de sel"),
            Landform::GlacialValley => Some("Vallée glaciaire en U"),
            Landform::Fjord => Some("Fjord"),
        }
    }
}

/// Timing & cache telemetry for each pipeline stage.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StageTiming {
    pub stage: String,
    pub duration_ms: f32,
    pub cache_hit: bool,
}

/// Summary planetary statistics for UI display.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorldStats {
    pub cell_count: usize,
    pub triangle_count: usize,
    pub avg_cell_km: f32,
    pub land_fraction: f32,
    pub min_elevation_m: f32,
    pub max_elevation_m: f32,
    pub mean_temp_c: f32,
    pub mean_moisture: f32,
    pub total_ms: f32,
    pub stages: Vec<StageTiming>,
}
