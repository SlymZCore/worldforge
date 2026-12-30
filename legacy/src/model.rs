//! Core Models, `planetgen`-Inspired World Parameters, Custom Palettes, Catalogue Archetypes & Data Sheet Stats

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorldPalette {
    pub shallow_sea: [u8; 3],
    pub deep_sea: [u8; 3],
    pub beach: [u8; 3],
    pub lowland_dry: [u8; 3],
    pub lowland_wet: [u8; 3],
    pub tropical: [u8; 3],
    pub desert: [u8; 3],
    pub highland: [u8; 3],
    pub rock: [u8; 3],
    pub snow: [u8; 3],
}

impl Default for WorldPalette {
    fn default() -> Self {
        Self {
            shallow_sea: [48, 124, 162],
            deep_sea: [11, 34, 74],
            beach: [216, 200, 158],
            lowland_dry: [176, 164, 114],
            lowland_wet: [84, 134, 70],
            tropical: [36, 98, 46],
            desert: [214, 182, 128],
            highland: [142, 134, 108],
            rock: [118, 112, 106],
            snow: [244, 247, 252],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorldParams {
    pub seed: String,
    pub archetype: String,

    // Physical dimensions (for realistic km/px scale & Fiche du Monde)
    pub radius_km: f32,
    pub density_gcm3: f32,

    // Tectonics & Geological Evolution
    pub continent_count: usize, // 0 = blank ocean, 1..=7 = exact N continents, 99 = free tectonic drift
    pub world_age_myr: f32,     // 0..=500 Ma
    pub plate_count: usize,     // 4..=24 weighted power-diagram plates
    pub tectonics: f32,         // 0..=1
    pub continents_share: f32,  // 0.12..=0.82

    // Terrain & Geomorphology (planetgen Terrain controls)
    pub frequency: f32,           // 0.5..=4.5
    pub octaves: u32,             // 2..=10
    pub warp: f32,                // 0..=1.5
    pub ridged: f32,              // 0..=1.0
    pub mountain_height: f32,     // 0..=1.4
    pub simulated_hd: bool,       // Relief simulé HD (FastScape Stream Power Law + Sédiments)
    pub simulation_strength: f32, // 0.1..=1.5
    pub carve_faults: bool,       // Failles, rifts et canyons creusés
    pub canyons: f32,             // 0..=1.0
    pub craters: f32,             // 0..=1.0
    pub volcanoes: f32,           // 0..=1.0
    pub calanques: f32,           // 0..=1.0 (fjords, rias & calanques entaillées)
    pub bump: f32,                // 0.2..=2.5

    // Oceans & Hydrology
    pub sea_level: f32,      // 0.18..=0.78
    pub river_density: f32,  // 0..=1.0
    pub lake_abundance: f32, // 0..=1.0
    pub reefs_atolls: f32,   // 0..=1.0
    pub depth_fade: f32,     // 0.04..=0.35
    pub molten_seas: bool,   // Mer de lave (pour mondes volcaniques extrêmes)

    // Climate, Winds & Biomes
    pub equator_temp_c: f32,  // -20..=65 °C
    pub pole_temp_c: f32,     // -70..=30 °C
    pub lapse_rate: f32,      // 0..=12 °C/km
    pub rain_shadow: f32,     // 0..=1.0
    pub moisture_level: f32,  // 0..=1.0
    pub seasonality: f32,     // 0..=1.0
    pub regional_variety: f32,// 0..=1.0
    pub ice_caps: bool,
    pub bioluminescence: f32, // 0..=1.0
    pub urbanization: f32,    // 0..=1.0

    // Resolution: (width, height) e.g. 1024x512 (2:1 planisphere) or 1440x720
    pub width: usize,
    pub height: usize,

    pub palette: WorldPalette,
}

impl Default for WorldParams {
    fn default() -> Self {
        Self {
            seed: "TER-004F9A2C".to_string(),
            archetype: "terrestre".to_string(),
            radius_km: 6371.0,
            density_gcm3: 5.51,

            continent_count: 3,
            world_age_myr: 185.0,
            plate_count: 15,
            tectonics: 0.82,
            continents_share: 0.42,

            frequency: 1.85,
            octaves: 7,
            warp: 0.62,
            ridged: 0.68,
            mountain_height: 0.76,
            simulated_hd: true,
            simulation_strength: 0.85,
            carve_faults: true,
            canyons: 0.30,
            craters: 0.0,
            volcanoes: 0.35,
            calanques: 0.45,
            bump: 1.15,

            sea_level: 0.45,
            river_density: 0.66,
            lake_abundance: 0.52,
            reefs_atolls: 0.35,
            depth_fade: 0.14,
            molten_seas: false,

            equator_temp_c: 29.0,
            pole_temp_c: -24.0,
            lapse_rate: 6.5,
            rain_shadow: 0.82,
            moisture_level: 0.54,
            seasonality: 0.42,
            regional_variety: 0.58,
            ice_caps: true,
            bioluminescence: 0.0,
            urbanization: 0.0,

            width: 1080,
            height: 540,
            palette: WorldPalette::default(),
        }
    }
}

impl WorldParams {
    pub fn apply_archetype(&mut self, arch: &str) {
        self.archetype = arch.to_string();
        let mut p = WorldPalette::default();
        self.molten_seas = false;
        self.bioluminescence = 0.0;
        self.urbanization = 0.0;
        self.craters = 0.0;

        match arch {
            "terrestre" => {
                *self = Self {
                    seed: self.seed.clone(),
                    width: self.width,
                    height: self.height,
                    ..Self::default()
                };
                return;
            }
            "gaia" => {
                self.continent_count = 4;
                self.continents_share = 0.46;
                self.sea_level = 0.44;
                self.moisture_level = 0.68;
                self.equator_temp_c = 27.0;
                self.pole_temp_c = -12.0;
                self.river_density = 0.78;
                self.lake_abundance = 0.65;
                self.reefs_atolls = 0.60;
                p.shallow_sea = [42, 156, 178];
                p.lowland_wet = [68, 138, 64];
                p.tropical = [28, 104, 48];
            }
            "supercontinent" => {
                self.continent_count = 1;
                self.continents_share = 0.54;
                self.sea_level = 0.43;
                self.mountain_height = 0.88;
                self.rain_shadow = 0.92;
                self.canyons = 0.52;
                p.desert = [204, 136, 94];
                p.lowland_dry = [182, 142, 102];
            }
            "archipel" => {
                self.continent_count = 6;
                self.continents_share = 0.24;
                self.sea_level = 0.54;
                self.volcanoes = 0.75;
                self.reefs_atolls = 0.88;
                self.calanques = 0.70;
                self.moisture_level = 0.74;
                p.shallow_sea = [44, 178, 188];
            }
            "forestiere" => {
                self.moisture_level = 0.82;
                self.equator_temp_c = 26.0;
                self.pole_temp_c = -8.0;
                self.river_density = 0.82;
                p.lowland_wet = [56, 118, 56];
                p.lowland_dry = [112, 142, 82];
                p.tropical = [24, 82, 38];
            }
            "lacustre" => {
                self.world_age_myr = 340.0;
                self.lake_abundance = 0.96;
                self.river_density = 0.86;
                self.equator_temp_c = 21.0;
                self.pole_temp_c = -26.0;
                self.calanques = 0.65;
                p.lowland_wet = [72, 116, 74];
                p.lowland_dry = [148, 132, 96];
            }
            "cascadienne" => {
                self.mountain_height = 0.92;
                self.calanques = 0.92;
                self.moisture_level = 0.76;
                self.equator_temp_c = 20.0;
                self.pole_temp_c = -22.0;
                p.lowland_wet = [44, 96, 68];
                p.shallow_sea = [38, 102, 132];
            }
            "provencale" => {
                self.calanques = 0.95;
                self.equator_temp_c = 31.0;
                self.pole_temp_c = 2.0;
                self.moisture_level = 0.44;
                self.ice_caps = false;
                p.shallow_sea = [36, 158, 176];
                p.deep_sea = [14, 48, 106];
                p.beach = [234, 226, 206];
                p.lowland_dry = [174, 166, 118];
                p.lowland_wet = [88, 122, 66];
                p.rock = [214, 208, 196]; // Falaises de calcaire blanc!
            }
            "tepuys" => {
                self.canyons = 0.82;
                self.moisture_level = 0.80;
                self.equator_temp_c = 32.0;
                self.pole_temp_c = 4.0;
                self.ice_caps = false;
                p.tropical = [26, 94, 42];
                p.highland = [156, 112, 84];
                p.rock = [172, 106, 76];
            }
            "bioluminescente" => {
                self.bioluminescence = 0.92;
                self.moisture_level = 0.75;
                p.shallow_sea = [26, 168, 186];
                p.deep_sea = [12, 24, 58];
                p.lowland_wet = [28, 126, 118];
                p.tropical = [42, 84, 124];
                p.lowland_dry = [108, 96, 134];
            }
            "dunes" => {
                self.sea_level = 0.28;
                self.continents_share = 0.65;
                self.moisture_level = 0.18;
                self.equator_temp_c = 44.0;
                self.pole_temp_c = -4.0;
                self.ice_caps = false;
                self.canyons = 0.55;
                p.desert = [224, 182, 118];
                p.lowland_dry = [196, 158, 108];
            }
            "mesa" => {
                self.sea_level = 0.34;
                self.canyons = 0.95;
                self.carve_faults = true;
                self.moisture_level = 0.26;
                self.equator_temp_c = 36.0;
                self.pole_temp_c = -8.0;
                p.desert = [204, 118, 76];
                p.lowland_dry = [184, 114, 78];
                p.highland = [156, 86, 62];
                p.rock = [132, 74, 58];
            }
            "outback" => {
                self.moisture_level = 0.28;
                self.equator_temp_c = 38.0;
                self.pole_temp_c = 2.0;
                self.ice_caps = false;
                self.lake_abundance = 0.45;
                p.desert = [194, 102, 64];
                p.lowland_dry = [172, 118, 74];
                p.lowland_wet = [104, 126, 72];
            }
            "steppe" => {
                self.continent_count = 2;
                self.continents_share = 0.55;
                self.moisture_level = 0.40;
                self.equator_temp_c = 25.0;
                self.pole_temp_c = -28.0;
                p.lowland_dry = [184, 174, 118];
                p.lowland_wet = [118, 146, 84];
            }
            "glaciaire" => {
                self.equator_temp_c = 4.0;
                self.pole_temp_c = -52.0;
                self.ice_caps = true;
                self.calanques = 0.80;
                p.lowland_wet = [92, 114, 96];
                p.lowland_dry = [148, 152, 142];
            }
            "volcanique" => {
                self.molten_seas = true;
                self.sea_level = 0.38;
                self.volcanoes = 0.95;
                self.carve_faults = true;
                self.equator_temp_c = 58.0;
                self.pole_temp_c = 18.0;
                self.ice_caps = false;
                self.moisture_level = 0.08;
                p.shallow_sea = [248, 112, 28];
                p.deep_sea = [142, 24, 12];
                p.beach = [48, 42, 42];
                p.lowland_dry = [64, 58, 58];
                p.desert = [52, 46, 48];
                p.highland = [86, 74, 72];
                p.rock = [42, 38, 40];
            }
            "amethyste" => {
                self.canyons = 0.65;
                self.carve_faults = true;
                p.shallow_sea = [96, 138, 196];
                p.deep_sea = [32, 28, 76];
                p.beach = [214, 196, 224];
                p.desert = [188, 158, 206];
                p.lowland_dry = [158, 132, 182];
                p.lowland_wet = [112, 88, 148];
                p.tropical = [86, 58, 126];
                p.rock = [126, 108, 146];
            }
            "ecumenopolis" => {
                self.urbanization = 0.88;
                self.continent_count = 3;
                self.continents_share = 0.46;
            }
            "vierge" => {
                self.continent_count = 0;
            }
            _ => {}
        }
        self.palette = p;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisplayLayer {
    Satellite,
    ReliefHypsometric,
    TectonicPlates,
    Temperature,
    PrecipitationWinds,
    BiomesAndFantasy,
    WatershedsErosion,
    FantasyParchment,
    HeightmapGrayscale,
}

impl DisplayLayer {
    pub fn from_str(s: &str) -> Self {
        match s {
            "relief" => Self::ReliefHypsometric,
            "plates" => Self::TectonicPlates,
            "temp" => Self::Temperature,
            "rain" => Self::PrecipitationWinds,
            "biomes" => Self::BiomesAndFantasy,
            "erosion" => Self::WatershedsErosion,
            "parchment" => Self::FantasyParchment,
            "heightmap" => Self::HeightmapGrayscale,
            _ => Self::Satellite,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapProjection {
    Equirectangular,
    Mercator,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RenderOptions {
    pub layer: DisplayLayer,
    pub layer_opacity: f32,
    pub projection: MapProjection,
    pub hillshade: bool,
    pub graticule: bool,
    pub coast_outline: bool,
    pub contours: bool,
    pub show_plates_overlay: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            layer: DisplayLayer::Satellite,
            layer_opacity: 1.0,
            projection: MapProjection::Equirectangular,
            hillshade: true,
            graticule: false,
            coast_outline: false,
            contours: false,
            show_plates_overlay: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FantasyRegion {
    Erase = 0,
    DeadLands = 1,
    EnchantedForest = 2,
    CrystalDesert = 3,
    CursedSwamp = 4,
    VolcanicAsh = 5,
    EternalFrost = 6,
    BlessedPlains = 7,
    UrbanMetropolis = 8,
}

impl FantasyRegion {
    pub fn from_code(c: u8) -> Self {
        match c {
            1 => Self::DeadLands,
            2 => Self::EnchantedForest,
            3 => Self::CrystalDesert,
            4 => Self::CursedSwamp,
            5 => Self::VolcanicAsh,
            6 => Self::EternalFrost,
            7 => Self::BlessedPlains,
            8 => Self::UrbanMetropolis,
            _ => Self::Erase,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WonderKind {
    SkyIslands,
    ShatteredLands,
    ArcaneMaelstrom,
    CelestialSpire,
    ImpactCrater,
}

impl WonderKind {
    pub fn from_str(s: &str) -> Self {
        match s {
            "shattered" => Self::ShatteredLands,
            "maelstrom" => Self::ArcaneMaelstrom,
            "spire" => Self::CelestialSpire,
            "crater" => Self::ImpactCrater,
            _ => Self::SkyIslands,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlacedWonder {
    pub id: u64,
    pub kind: WonderKind,
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub intensity: f32,
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapMarker {
    pub id: u64,
    pub name: String,
    pub category: String, // "region", "city", "magic", "sea"
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlateSummary {
    pub id: usize,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub is_continental: bool,
    pub area_pct: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WorldDataSheet {
    pub elapsed_ms: u128,
    pub width: usize,
    pub height: usize,
    pub world_code: String,
    pub summary_text: String,
    pub habitability_verdict: String,

    // Dimensions
    pub radius_km: f32,
    pub circumference_km: f32,
    pub surface_million_km2: f32,
    pub gravity_g: f32,
    pub escape_kms: f32,
    pub km_per_pixel: f32,

    // Surface shares
    pub ocean_pct: f32,
    pub land_pct: f32,
    pub ice_pct: f32,
    pub lake_pct: f32,
    pub continent_count: usize,
    pub plate_count: usize,
    pub continental_plates: usize,
    pub highest_peak_m: i32,
    pub deepest_trench_m: i32,

    // Temperatures
    pub temp_equator_c: f32,
    pub temp_poles_c: f32,
    pub temp_mean_c: f32,

    // Vector overlays for UI canvas
    pub plates: Vec<PlateSummary>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CellProbe {
    pub lat_deg: f32,
    pub lon_deg: f32,
    pub biome_name: String,
    pub altitude_m: i32,
    pub slope_deg: f32,
    pub temperature_c: f32,
    pub rainfall_mm: i32,
    pub river_flow: f32,
    pub plate_id: usize,
    pub plate_continental: bool,
    pub is_ocean: bool,
    pub is_lake: bool,
}

#[derive(Serialize, Deserialize)]
pub struct SavedProject {
    pub width: usize,
    pub height: usize,
    pub params: WorldParams,
    pub wonders: Vec<PlacedWonder>,
    pub markers: Vec<MapMarker>,
    pub sculpt_sparse: Vec<(usize, f32)>,
    pub region_sparse: Vec<(usize, u8, f32)>,
}

pub const BIOME_NAMES: [&str; 38] = [
    "Fosse océanique de subduction", // 0
    "Plaine abyssale",               // 1
    "Océan ouvert",                  // 2
    "Plateau continental",           // 3
    "Lagon & Récifs coralliens",     // 4
    "Banquise & Glaces dérivantes",  // 5
    "Lac d'eau douce",               // 6
    "Fleuve",                        // 7
    "Plage & Cordon littoral",       // 8
    "Plaine alluviale & Delta",      // 9
    "Prairie tempérée",              // 10
    "Forêt tempérée de feuillus",    // 11
    "Forêt pluviale océanique",      // 12
    "Maquis, Garrigue & Steppe",     // 13
    "Haut-plateau & Désert froid",   // 14
    "Erg & Dunes désertiques",       // 15
    "Savane arborée",                // 16
    "Forêt tropicale de mousson",    // 17
    "Jungle équatoriale dense",      // 18
    "Taïga boréale",                 // 19
    "Toundra & Tourbières",          // 20
    "Piémonts & Massif ancien",      // 21
    "Escarpement & Canyon rocheux",  // 22
    "Chaîne alpine",                 // 23
    "Cordillère volcanique",         // 24
    "Inlandsis & Neiges éternelles", // 25
    "Océan de Lave incandescente",   // 26
    "Métropole / Écuménopolis",      // 27
    "Terres Mortes & Désolation",    // 28
    "Fleuve Cendré",                 // 29
    "Forêt Enchantée / Sylve",       // 30
    "Désert de Verre & Cristal",     // 31
    "Marais Maudit & Brumes",        // 32
    "Terres de Cendre & Braise",     // 33
    "Faille de Magma",               // 34
    "Royaume d'Hiver Éternel",       // 35
    "Plaines Dorées Bénies",         // 36
    "Île Volante Céleste",           // 37
];
