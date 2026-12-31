use crate::hand::Stroke;
use crate::sketch::Sketch;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[inline]
fn hash_f32<H: Hasher>(v: f32, state: &mut H) {
    // Normalize -0.0 to +0.0 and quantize to 1e-5 for stable hashing.
    let bits = if v == 0.0 { 0u32 } else { v.to_bits() };
    bits.hash(state);
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeshParams {
    /// Icosahedron subdivision level: 4 (2.5k), 5 (10k), 6 (41k), 7 (164k), 8 (5.9M cells, ~10 km on Earth).
    pub subdivision: u32,
}

impl Default for MeshParams {
    fn default() -> Self {
        Self { subdivision: 7 }
    }
}

impl Hash for MeshParams {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.subdivision.hash(state);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanetParams {
    pub radius_km: f32,
    pub gravity_ms2: f32,
    pub axial_tilt_deg: f32,
    pub rotation_hours: f32,
    /// Target fraction of surface covered by land (0.05..=0.85).
    pub land_fraction: f32,
}

impl Default for PlanetParams {
    fn default() -> Self {
        Self {
            radius_km: 6371.0,
            gravity_ms2: 9.81,
            axial_tilt_deg: 23.4,
            rotation_hours: 24.0,
            land_fraction: 0.30,
        }
    }
}

impl Hash for PlanetParams {
    fn hash<H: Hasher>(&self, state: &mut H) {
        hash_f32(self.radius_km, state);
        hash_f32(self.gravity_ms2, state);
        hash_f32(self.axial_tilt_deg, state);
        hash_f32(self.rotation_hours, state);
        hash_f32(self.land_fraction, state);
    }
}

fn default_drift_myr() -> f32 {
    80.0
}
fn default_hotspot_count() -> usize {
    6
}
fn default_supercontinent_cycle() -> f32 {
    0.35
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TectonicParams {
    pub plate_count: usize,
    /// Fraction of plates that bear the core of a continent (0.15..=0.80): more of them make more
    /// & smaller continents. Their total area follows `PlanetParams::land_fraction`.
    pub continental_ratio: f32,
    /// Strength of mountain building along convergent boundaries (0.0..=2.0).
    pub orogeny_strength: f32,
    /// Domain warp & fractal detail amplitude (0.0..=1.5).
    pub relief_roughness: f32,
    /// Geological drift duration in Millions of Years (0..=250 Ma).
    #[serde(default = "default_drift_myr")]
    pub drift_myr: f32,
    /// Number of deep mantle plume hotspots creating volcanic island chains (0..=16).
    #[serde(default = "default_hotspot_count")]
    pub hotspot_count: usize,
    /// Wilson cycle clustering bias: 0 = dispersed continents, 1 = Pangaea-like supercontinent.
    #[serde(default = "default_supercontinent_cycle")]
    pub supercontinent_cycle: f32,
}

impl Default for TectonicParams {
    fn default() -> Self {
        Self {
            plate_count: 14,
            continental_ratio: 0.38,
            orogeny_strength: 1.0,
            relief_roughness: 0.65,
            drift_myr: default_drift_myr(),
            hotspot_count: default_hotspot_count(),
            supercontinent_cycle: default_supercontinent_cycle(),
        }
    }
}

impl Hash for TectonicParams {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.plate_count.hash(state);
        hash_f32(self.continental_ratio, state);
        hash_f32(self.orogeny_strength, state);
        hash_f32(self.relief_roughness, state);
        hash_f32(self.drift_myr, state);
        self.hotspot_count.hash(state);
        hash_f32(self.supercontinent_cycle, state);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ErosionParams {
    /// Overall strength of erosion (0.0 = none ..=2.0).
    pub strength: f32,
    /// Share of glaciers: U-shaped valleys, fjords & glacial lakes (0.0..=2.0).
    #[serde(default = "one")]
    pub glacial: f32,
    /// Share of rockfalls on slopes too steep to hold (0.0..=2.0).
    #[serde(default = "one")]
    pub thermal: f32,
    /// Times the rain is recomputed on the relief it carves (1..=2).
    #[serde(default = "default_coupling_passes")]
    pub coupling_passes: u32,
}

fn one() -> f32 {
    1.0
}
fn default_coupling_passes() -> u32 {
    2
}

impl Default for ErosionParams {
    fn default() -> Self {
        Self { strength: 1.0, glacial: 1.0, thermal: 1.0, coupling_passes: default_coupling_passes() }
    }
}

impl Hash for ErosionParams {
    fn hash<H: Hasher>(&self, state: &mut H) {
        hash_f32(self.strength, state);
        hash_f32(self.glacial, state);
        hash_f32(self.thermal, state);
        self.coupling_passes.hash(state);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AtmosphereParams {
    /// Seasonal solar declination phase: -1.0 (Southern Summer / Boreal Winter),
    /// 0.0 (Equinox / Annual mean), +1.0 (Boreal Summer / Austral Winter).
    pub season_phase: f32,
    /// Multiplier for meridional & land-sea thermal pressure gradients (0.3..=2.0).
    pub pressure_contrast: f32,
    /// Strength of mountain wind deflection, windward rain & leeward rain shadow (0.0..=2.0).
    pub orographic_strength: f32,
    /// Inland advection reach of maritime air masses (0.3..=2.0).
    pub moisture_transport: f32,
}

impl Default for AtmosphereParams {
    fn default() -> Self {
        Self {
            season_phase: 0.0,
            pressure_contrast: 1.0,
            orographic_strength: 1.0,
            moisture_transport: 1.0,
        }
    }
}

impl Hash for AtmosphereParams {
    fn hash<H: Hasher>(&self, state: &mut H) {
        hash_f32(self.season_phase, state);
        hash_f32(self.pressure_contrast, state);
        hash_f32(self.orographic_strength, state);
        hash_f32(self.moisture_transport, state);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClimateParams {
    /// Global mean surface temperature offset in °C (-20..=+20).
    pub temp_offset_c: f32,
    /// Global moisture multiplier (0.2..=2.0).
    pub moisture_scale: f32,
    /// Atmospheric lapse rate in °C per km of elevation (default 6.5).
    pub lapse_rate_c_per_km: f32,
}

impl Default for ClimateParams {
    fn default() -> Self {
        Self {
            temp_offset_c: 0.0,
            moisture_scale: 1.0,
            lapse_rate_c_per_km: 6.5,
        }
    }
}

impl Hash for ClimateParams {
    fn hash<H: Hasher>(&self, state: &mut H) {
        hash_f32(self.temp_offset_c, state);
        hash_f32(self.moisture_scale, state);
        hash_f32(self.lapse_rate_c_per_km, state);
    }
}

/// Complete, serializable world configuration grouped by pipeline stage.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorldParams {
    pub seed: String,
    pub preset: String,
    pub mesh: MeshParams,
    pub planet: PlanetParams,
    pub tectonics: TectonicParams,
    #[serde(default)]
    pub erosion: ErosionParams,
    #[serde(default)]
    pub atmosphere: AtmosphereParams,
    pub climate: ClimateParams,
    /// Map drawn by hand that continents & mountains follow, instead of `land_fraction` & `continental_ratio`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch: Option<Sketch>,
    /// Changes made by hand on the finished world.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<Stroke>,
}

impl Default for WorldParams {
    fn default() -> Self {
        Self {
            seed: "terra-001".to_string(),
            preset: "terrestre".to_string(),
            mesh: MeshParams::default(),
            planet: PlanetParams::default(),
            tectonics: TectonicParams::default(),
            erosion: ErosionParams::default(),
            atmosphere: AtmosphereParams::default(),
            climate: ClimateParams::default(),
            sketch: None,
            edits: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PresetInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub params: WorldParams,
}

/// Level of the worlds proposed to the user, the finest one.
pub const FINEST: u32 = 8;

impl WorldParams {
    /// Changes made by hand that rivers & lakes must follow, in order.
    pub fn ground_edits(&self) -> Vec<Stroke> {
        self.edits.iter().filter(|s| s.moves_water()).cloned().collect()
    }

    pub fn clamped(mut self) -> Self {
        self.mesh.subdivision = self.mesh.subdivision.clamp(4, FINEST);
        self.planet.radius_km = self.planet.radius_km.clamp(1500.0, 15000.0);
        self.planet.gravity_ms2 = self.planet.gravity_ms2.clamp(2.0, 25.0);
        self.planet.axial_tilt_deg = self.planet.axial_tilt_deg.clamp(0.0, 60.0);
        self.planet.rotation_hours = self.planet.rotation_hours.clamp(6.0, 240.0);
        self.planet.land_fraction = self.planet.land_fraction.clamp(0.05, 0.85);
        self.tectonics.plate_count = self.tectonics.plate_count.clamp(4, 32);
        self.tectonics.continental_ratio = self.tectonics.continental_ratio.clamp(0.15, 0.80);
        self.tectonics.orogeny_strength = self.tectonics.orogeny_strength.clamp(0.0, 2.0);
        self.tectonics.relief_roughness = self.tectonics.relief_roughness.clamp(0.0, 1.5);
        self.tectonics.drift_myr = self.tectonics.drift_myr.clamp(0.0, 250.0);
        self.tectonics.hotspot_count = self.tectonics.hotspot_count.clamp(0, 16);
        self.tectonics.supercontinent_cycle = self.tectonics.supercontinent_cycle.clamp(0.0, 1.0);
        self.erosion.strength = self.erosion.strength.clamp(0.0, 2.0);
        self.erosion.glacial = self.erosion.glacial.clamp(0.0, 2.0);
        self.erosion.thermal = self.erosion.thermal.clamp(0.0, 2.0);
        self.erosion.coupling_passes = self.erosion.coupling_passes.clamp(1, 2);
        self.atmosphere.season_phase = self.atmosphere.season_phase.clamp(-1.0, 1.0);
        self.atmosphere.pressure_contrast = self.atmosphere.pressure_contrast.clamp(0.3, 2.0);
        self.atmosphere.orographic_strength = self.atmosphere.orographic_strength.clamp(0.0, 2.0);
        self.atmosphere.moisture_transport = self.atmosphere.moisture_transport.clamp(0.3, 2.0);
        self.climate.temp_offset_c = self.climate.temp_offset_c.clamp(-25.0, 25.0);
        self.climate.moisture_scale = self.climate.moisture_scale.clamp(0.15, 2.2);
        self.climate.lapse_rate_c_per_km = self.climate.lapse_rate_c_per_km.clamp(2.0, 12.0);
        self.sketch = self.sketch.filter(|s| !s.is_blank());
        self.edits = self.edits.into_iter().filter_map(Stroke::clamped).collect();
        self
    }

    pub fn from_preset(id: &str, seed: &str) -> Self {
        let mut p = Self::default();
        p.seed = seed.to_string();
        p.preset = id.to_string();
        match id {
            "supercontinent" => {
                p.planet.land_fraction = 0.42;
                p.tectonics.plate_count = 8;
                p.tectonics.continental_ratio = 0.50;
                p.tectonics.orogeny_strength = 1.35;
                p.tectonics.drift_myr = 140.0;
                p.tectonics.hotspot_count = 4;
                p.tectonics.supercontinent_cycle = 0.85;
                p.climate.moisture_scale = 0.82;
            }
            "ocean" => {
                p.planet.land_fraction = 0.12;
                p.tectonics.plate_count = 18;
                p.tectonics.continental_ratio = 0.22;
                p.tectonics.orogeny_strength = 0.9;
                p.tectonics.drift_myr = 110.0;
                p.tectonics.hotspot_count = 11;
                p.tectonics.supercontinent_cycle = 0.10;
                p.climate.moisture_scale = 1.35;
            }
            "aride" => {
                p.planet.land_fraction = 0.68;
                p.tectonics.plate_count = 12;
                p.tectonics.continental_ratio = 0.65;
                p.tectonics.supercontinent_cycle = 0.55;
                p.climate.temp_offset_c = 7.5;
                p.climate.moisture_scale = 0.35;
            }
            "glaciaire" => {
                p.planet.land_fraction = 0.34;
                p.planet.axial_tilt_deg = 28.0;
                p.tectonics.drift_myr = 65.0;
                p.climate.temp_offset_c = -12.0;
                p.climate.moisture_scale = 0.75;
            }
            _ => {
                p.preset = "terrestre".to_string();
            }
        }
        p
    }

    /// The first one is that of the first start.
    pub fn presets() -> Vec<PresetInfo> {
        let mut presets = vec![
            PresetInfo {
                id: "terrestre".into(),
                name: "Terrestre".into(),
                description: "Équilibre terre/océan (30%), 14 plaques, climat tempéré.".into(),
                params: Self::from_preset("terrestre", "terra-001"),
            },
            PresetInfo {
                id: "supercontinent".into(),
                name: "Supercontinent".into(),
                description: "Grandes masses continentales, chaînes alpines massives, intérieur sec.".into(),
                params: Self::from_preset("supercontinent", "pangaea-42"),
            },
            PresetInfo {
                id: "ocean".into(),
                name: "Monde-Océan".into(),
                description: "Archipels volcaniques et petites îles (12% terres), très humide.".into(),
                params: Self::from_preset("ocean", "thalassa-7"),
            },
            PresetInfo {
                id: "aride".into(),
                name: "Monde Aride".into(),
                description: "Vastes déserts, mers intérieures (68% terres), climat chaud.".into(),
                params: Self::from_preset("aride", "arrakis-9"),
            },
            PresetInfo {
                id: "glaciaire".into(),
                name: "Ère Glaciaire".into(),
                description: "Calottes polaires étendues, toundra et taïga dominantes (-12°C).".into(),
                params: Self::from_preset("glaciaire", "borealis-3"),
            },
        ];
        presets.iter_mut().for_each(|p| p.params.mesh.subdivision = FINEST);
        presets
    }
}
