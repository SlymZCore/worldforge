use world_core::state::precipitation_mm;
use world_core::{Rock, RockFamily};
use world_core::{Biome, BoundaryType, Koppen, Landform, Permafrost, Soil, Surface};
use world_sim::ocean::{sea_ice_cover, sea_surface_c};
use world_sim::WorldSnapshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderLayer {
    Physical,
    Elevation,
    Plates,
    Winds,
    Pressure,
    Temperature,
    Moisture,
    Biomes,
    Currents,
    SeaSurface,
    /// Yearly rain & snow.
    Precipitation,
    /// Gap between summer & winter.
    ThermalRange,
    /// Rivers by Strahler order, catchments, lakes & landforms built by water.
    Hydrology,
    /// Rock removed or laid down by erosion.
    Erosion,
    /// Kinds of rock at the surface.
    Geology,
    /// Köppen-Geiger climate classes.
    Koppen,
    Soils,
    /// Share of the ground under trees & grass.
    Vegetation,
    /// Permanent snow, permafrost & sea ice.
    Cryosphere,
    /// Coral reefs, and the waters that suit them.
    Reefs,
}

impl RenderLayer {
    /// Layers showing the ground itself, sea floor included. The others describe the air or the
    /// water surface, which lies flat over the sea.
    pub fn shows_sea_floor(self) -> bool {
        matches!(self, Self::Physical | Self::Elevation | Self::Plates | Self::Geology)
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "elevation" | "hypso" => Self::Elevation,
            "plates" | "tectonics" => Self::Plates,
            "winds" | "wind" => Self::Winds,
            "pressure" | "mslp" => Self::Pressure,
            "temperature" | "temp" => Self::Temperature,
            "moisture" | "precip" => Self::Moisture,
            "biomes" => Self::Biomes,
            "currents" => Self::Currents,
            "sst" => Self::SeaSurface,
            "precipitation" => Self::Precipitation,
            "thermal_range" => Self::ThermalRange,
            "hydrology" => Self::Hydrology,
            "erosion" => Self::Erosion,
            "geology" => Self::Geology,
            "koppen" => Self::Koppen,
            "soils" => Self::Soils,
            "vegetation" => Self::Vegetation,
            "cryosphere" => Self::Cryosphere,
            "reefs" => Self::Reefs,
            _ => Self::Physical,
        }
    }
}

#[inline]
pub fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
    ]
}

#[inline]
pub fn scale_rgb(c: [u8; 3], f: f32) -> [u8; 3] {
    [
        (c[0] as f32 * f).clamp(0.0, 255.0) as u8,
        (c[1] as f32 * f).clamp(0.0, 255.0) as u8,
        (c[2] as f32 * f).clamp(0.0, 255.0) as u8,
    ]
}

fn ramp(stops: &[(f32, [u8; 3])], v: f32) -> [u8; 3] {
    if v <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        if v <= w[1].0 {
            let t = (v - w[0].0) / (w[1].0 - w[0].0).max(1e-6);
            return lerp_rgb(w[0].1, w[1].1, t);
        }
    }
    stops[stops.len() - 1].1
}

pub fn biome_color(b: Biome) -> [u8; 3] {
    match b {
        Biome::DeepOcean => [14, 42, 82],
        Biome::ShallowOcean => [42, 118, 162],
        Biome::SeaIce => [206, 226, 240],
        Biome::CoralReef => [255, 128, 112],
        Biome::PolarIce => [236, 243, 249],
        Biome::PolarDesert => [176, 178, 172],
        Biome::Tundra => [138, 152, 134],
        Biome::BorealForest => [52, 92, 66],
        Biome::TemperateGrassland => [156, 168, 96],
        Biome::TemperateForest => [68, 122, 64],
        Biome::TemperateRainforest => [34, 96, 62],
        Biome::Mediterranean => [150, 142, 62],
        Biome::SubtropicalForest => [92, 148, 74],
        Biome::ColdDesert => [190, 176, 156],
        Biome::SubtropicalDesert => [226, 190, 128],
        Biome::XericShrubland => [204, 160, 92],
        Biome::Savanna => [196, 186, 84],
        Biome::TropicalSeasonalForest => [78, 134, 58],
        Biome::TropicalRainforest => [28, 92, 42],
        Biome::Mangrove => [22, 112, 98],
        Biome::AlpineMeadow => [150, 170, 128],
        Biome::AlpineRock => [124, 116, 108],
        Biome::AlpineSnow => [244, 247, 252],
    }
}

/// Colors of geological maps: pink granites, violet to dark lavas, blue limestones, green chalk,
/// yellow & orange sands, purple metamorphic rocks.
pub fn rock_map_color(r: Rock) -> [u8; 3] {
    use Rock::*;
    match r {
        Granite => [238, 92, 104],
        Granodiorite => [244, 138, 134],
        Diorite => [206, 74, 118],
        Gabbro => [116, 42, 74],
        Syenite => [250, 122, 164],
        Basalt => [74, 52, 92],
        Dolerite => [44, 32, 60],
        Andesite => [150, 86, 150],
        Dacite => [186, 126, 184],
        Rhyolite => [234, 160, 208],
        Phonolite => [120, 104, 170],
        Obsidian => [22, 18, 30],
        Tuff => [222, 196, 226],
        Ignimbrite => [208, 112, 168],
        Scoria => [150, 40, 40],
        Conglomerate => [204, 128, 52],
        RedSandstone => [214, 92, 44],
        Sandstone => [246, 192, 84],
        Siltstone => [206, 158, 108],
        Shale => [134, 126, 112],
        Clay => [178, 148, 130],
        Flysch => [172, 172, 84],
        Limestone => [86, 172, 226],
        Dolomite => [50, 124, 196],
        Chalk => [178, 224, 150],
        Marl => [128, 196, 196],
        Chert => [156, 50, 66],
        IronFormation => [120, 30, 24],
        Gypsum => [244, 224, 240],
        RockSalt => [255, 246, 250],
        Coal => [34, 34, 34],
        Reef => [130, 220, 236],
        Slate => [92, 104, 146],
        Schist => [146, 148, 194],
        Gneiss => [196, 134, 158],
        Migmatite => [226, 158, 160],
        Quartzite => [250, 226, 142],
        Marble => [196, 212, 246],
        Amphibolite => [62, 100, 78],
        Greenstone => [82, 154, 98],
        Serpentinite => [32, 128, 84],
        Eclogite => [120, 90, 40],
        Granulite => [128, 84, 96],
        Alluvium => [250, 240, 176],
        Sand => [255, 224, 130],
        Till => [196, 204, 168],
        Ooze => [198, 190, 160],
        _ => r.info().color,
    }
}

/// Colors of the reference maps of Peel et al. (2007) & Beck et al. (2018).
pub fn koppen_color(k: Koppen) -> [u8; 3] {
    match k {
        Koppen::Af => [0, 0, 255],
        Koppen::Am => [0, 120, 255],
        Koppen::Aw => [70, 170, 250],
        Koppen::As => [130, 200, 250],
        Koppen::BWh => [255, 0, 0],
        Koppen::BWk => [255, 150, 150],
        Koppen::BSh => [245, 165, 0],
        Koppen::BSk => [255, 220, 100],
        Koppen::Csa => [255, 255, 0],
        Koppen::Csb => [200, 200, 0],
        Koppen::Csc => [150, 150, 0],
        Koppen::Cwa => [150, 255, 150],
        Koppen::Cwb => [100, 200, 100],
        Koppen::Cwc => [50, 150, 50],
        Koppen::Cfa => [200, 255, 80],
        Koppen::Cfb => [100, 255, 80],
        Koppen::Cfc => [50, 200, 0],
        Koppen::Dsa => [255, 0, 255],
        Koppen::Dsb => [200, 0, 200],
        Koppen::Dsc => [150, 50, 150],
        Koppen::Dsd => [150, 100, 150],
        Koppen::Dwa => [170, 175, 255],
        Koppen::Dwb => [90, 120, 220],
        Koppen::Dwc => [75, 80, 180],
        Koppen::Dwd => [50, 0, 135],
        Koppen::Dfa => [0, 255, 255],
        Koppen::Dfb => [55, 200, 255],
        Koppen::Dfc => [0, 125, 125],
        Koppen::Dfd => [0, 70, 95],
        Koppen::ET => [178, 178, 178],
        Koppen::EF => [102, 102, 102],
    }
}

pub fn soil_color(s: Soil) -> [u8; 3] {
    match s {
        Soil::Ice => [240, 246, 252],
        Soil::Cryosol => [150, 176, 208],
        Soil::Leptosol => [142, 138, 134],
        Soil::Andosol => [78, 34, 62],
        Soil::Fluvisol => [70, 142, 178],
        Soil::Histosol => [44, 62, 58],
        Soil::Gleysol => [104, 134, 132],
        Soil::Podzol => [140, 160, 112],
        Soil::Luvisol => [186, 128, 76],
        Soil::Cambisol => [214, 172, 110],
        Soil::Chernozem => [54, 40, 34],
        Soil::Kastanozem => [130, 88, 58],
        Soil::RedLuvisol => [206, 84, 60],
        Soil::Acrisol => [232, 138, 64],
        Soil::Ferralsol => [164, 38, 30],
        Soil::Lixisol => [238, 172, 142],
        Soil::Calcisol => [246, 228, 158],
        Soil::Arenosol => [250, 206, 92],
        Soil::Solonchak => [236, 190, 226],
    }
}

const BARE_GROUND_COLOR: [u8; 3] = [222, 200, 162];
const GRASS_COLOR: [u8; 3] = [176, 190, 84];
const TREES_COLOR: [u8; 3] = [16, 78, 38];
const PERMANENT_SNOW_COLOR: [u8; 3] = [250, 252, 255];

/// Mix of bare ground, grass & trees.
pub fn vegetation_color(s: &Surface) -> [u8; 3] {
    if s.permanent_snow {
        return PERMANENT_SNOW_COLOR;
    }
    let bare = 1.0 - s.trees - s.grass;
    [0, 1, 2].map(|k| {
        (f32::from(BARE_GROUND_COLOR[k]) * bare + f32::from(GRASS_COLOR[k]) * s.grass + f32::from(TREES_COLOR[k]) * s.trees) as u8
    })
}

fn permafrost_color(p: Permafrost) -> [u8; 3] {
    match p {
        Permafrost::None => [132, 128, 108],
        Permafrost::Sporadic => [168, 190, 214],
        Permafrost::Discontinuous => [104, 144, 206],
        Permafrost::Continuous => [66, 78, 170],
    }
}

pub fn cryosphere_color(s: &Surface) -> [u8; 3] {
    if s.permanent_snow { PERMANENT_SNOW_COLOR } else { permafrost_color(s.permafrost) }
}

const LASTING_SEA_ICE_COLOR: [u8; 3] = [176, 224, 236];
const WINTER_SEA_ICE_COLOR: [u8; 3] = [70, 130, 160];

/// Sea ice of the warmest & coldest months, given the temperature of the air.
pub fn sea_ice_color(coldest_c: f32, warmest_c: f32) -> [u8; 3] {
    let winter = lerp_rgb(PLAIN_SEA_COLOR, WINTER_SEA_ICE_COLOR, sea_ice_cover(coldest_c));
    lerp_rgb(winter, LASTING_SEA_ICE_COLOR, sea_ice_cover(warmest_c))
}

const REEF_COLOR: [u8; 3] = [255, 112, 96];
const REEF_WATER_COLOR: [u8; 3] = [32, 128, 140];
const MUDDY_WATER_COLOR: [u8; 3] = [150, 116, 70];

/// `suitable` waters in teal, with the `reef`s that grow in their shallows; muddy ones in brown.
pub fn reef_color(suitable: f32, reef: f32, sediment_mg_l: f32) -> [u8; 3] {
    let water = lerp_rgb(PLAIN_SEA_COLOR, REEF_WATER_COLOR, suitable);
    let water = lerp_rgb(water, MUDDY_WATER_COLOR, (sediment_mg_l / 30.0).min(1.0).sqrt() * 0.85);
    lerp_rgb(water, REEF_COLOR, reef)
}

/// Legend of a layer, made of the very colors & classes it is drawn with.
pub struct Legend {
    pub layer: &'static str,
    pub title: &'static str,
    pub columns: u8,
    pub items: Vec<([u8; 3], String)>,
}

pub fn legends() -> Vec<Legend> {
    let own = |v: &[([u8; 3], &str)]| v.iter().map(|&(c, l)| (c, l.to_string())).collect::<Vec<_>>();
    let mix = |trees: f32, grass: f32| lerp_rgb(lerp_rgb(BARE_GROUND_COLOR, GRASS_COLOR, grass), TREES_COLOR, trees);
    let mut ice = vec![(PERMANENT_SNOW_COLOR, "Neiges éternelles".to_string())];
    ice.extend([Permafrost::Continuous, Permafrost::Discontinuous, Permafrost::Sporadic].map(|p| {
        (permafrost_color(p), format!("Pergélisol {}", p.label_fr().to_lowercase()))
    }));
    ice.extend(own(&[
        (permafrost_color(Permafrost::None), "Sol non gelé"),
        (LASTING_SEA_ICE_COLOR, "Banquise permanente"),
        (WINTER_SEA_ICE_COLOR, "Banquise d'hiver"),
    ]));
    vec![
        Legend {
            layer: "geology",
            title: "Roches en surface",
            columns: 3,
            items: Rock::ALL
                .iter()
                .filter(|r| r.info().family != RockFamily::Mantle || **r == Rock::Peridotite)
                .map(|&r| (rock_map_color(r), r.info().label.to_string()))
                .collect(),
        },
        Legend {
            layer: "koppen",
            title: "Climats (Köppen-Geiger)",
            columns: 4,
            items: Koppen::ALL.iter().map(|&k| (koppen_color(k), format!("{k:?}"))).collect(),
        },
        Legend {
            layer: "biomes",
            title: "Biomes",
            columns: 2,
            items: Biome::ALL.iter().map(|&b| (biome_color(b), b.label_fr().to_string())).collect(),
        },
        Legend {
            layer: "soils",
            title: "Types de sol (WRB)",
            columns: 2,
            items: Soil::ALL.iter().map(|&s| (soil_color(s), s.label_fr().to_string())).collect(),
        },
        Legend {
            layer: "vegetation",
            title: "Couvert végétal",
            columns: 2,
            items: vec![
                (mix(0.95, 0.0), "Forêt dense".into()),
                (mix(0.5, 1.0), "Forêt claire / savane".into()),
                (mix(0.0, 1.0), "Herbes, mousses, buissons".into()),
                (mix(0.0, 0.4), "Végétation clairsemée".into()),
                (BARE_GROUND_COLOR, "Sol nu".into()),
                (PERMANENT_SNOW_COLOR, "Neige permanente".into()),
            ],
        },
        Legend { layer: "cryosphere", title: "Neige, pergélisol & banquise", columns: 2, items: ice },
        Legend {
            layer: "reefs",
            title: "Récifs coralliens",
            columns: 1,
            items: own(&[
                (REEF_COLOR, "Récif (eau chaude, claire, < 50 m)"),
                (REEF_WATER_COLOR, "Eau favorable, mais trop profonde"),
                (MUDDY_WATER_COLOR, "Eau trouble (boue des fleuves)"),
                (PLAIN_SEA_COLOR, "Trop froid ou remontée d'eau profonde"),
            ]),
        },
    ]
}

fn plate_palette(id: u16, is_cont: bool) -> [u8; 3] {
    // Unambiguous semantic palette:
    // - Continental plates: warm ochre / terracotta / sand tones
    // - Oceanic plates: cool deep navy / slate / teal-blue tones
    let t = ((id as f32 * 0.6180339) % 1.0).clamp(0.0, 1.0);
    if is_cont {
        ramp(
            &[
                (0.00, [186, 152, 108]),
                (0.33, [168, 132, 98]),
                (0.66, [196, 168, 118]),
                (1.00, [154, 128, 104]),
            ],
            t,
        )
    } else {
        ramp(
            &[
                (0.00, [26, 56, 98]),
                (0.33, [34, 72, 114]),
                (0.66, [22, 64, 106]),
                (1.00, [40, 78, 118]),
            ],
            t,
        )
    }
}

pub const SEA_ICE_COLOR: [u8; 3] = [214, 232, 244];

/// Warm currents in red, cold ones in blue, brighter where the water runs fast.
pub fn current_color(heat_anomaly_c: f32, speed_ms: f32) -> [u8; 3] {
    let c = ramp(
        &[
            (0.0, [92, 196, 255]),
            (0.25, [40, 120, 214]),
            (0.46, [22, 48, 84]),
            (0.54, [40, 46, 72]),
            (0.75, [206, 84, 52]),
            (1.0, [255, 190, 92]),
        ],
        (heat_anomaly_c / 14.0 + 0.5).clamp(0.0, 1.0),
    );
    scale_rgb(c, 0.72 + 0.55 * (speed_ms / 0.9).clamp(0.0, 1.0).sqrt())
}

/// Sea surface temperature, whitening where the sea freezes.
pub fn sst_color(air_c: f32) -> [u8; 3] {
    let water = ramp(
        &[
            (0.0, [44, 40, 130]),
            (0.18, [38, 98, 196]),
            (0.38, [46, 172, 204]),
            (0.58, [122, 208, 140]),
            (0.76, [246, 212, 92]),
            (0.90, [240, 124, 54]),
            (1.0, [188, 32, 44]),
        ],
        ((sea_surface_c(air_c) + 2.0) / 33.0).clamp(0.0, 1.0),
    );
    lerp_rgb(water, SEA_ICE_COLOR, sea_ice_cover(air_c))
}

pub const SALT_COLOR: [u8; 3] = [238, 232, 220];
pub const ALLUVIAL_COLOR: [u8; 3] = [112, 146, 74];
/// Same landforms on the hydrology map.
pub const DELTA_MAP_COLOR: [u8; 3] = [40, 150, 96];
pub const GLACIAL_COLOR: [u8; 3] = [150, 196, 226];
pub const DELTA_COLOR: [u8; 3] = [78, 132, 66];
/// Sea of the layers that only describe the land.
pub const PLAIN_SEA_COLOR: [u8; 3] = [18, 40, 70];

fn precipitation_color(mm: f32) -> [u8; 3] {
    ramp(
        &[
            (0.0, [222, 190, 132]),
            (250.0, [226, 214, 150]),
            (600.0, [150, 196, 122]),
            (1200.0, [62, 160, 132]),
            (2200.0, [34, 104, 168]),
            (3600.0, [62, 44, 138]),
        ],
        mm,
    )
}

fn thermal_range_color(range_c: f32) -> [u8; 3] {
    ramp(
        &[
            (0.0, [28, 60, 110]),
            (8.0, [52, 138, 160]),
            (18.0, [150, 200, 140]),
            (30.0, [244, 206, 98]),
            (42.0, [224, 104, 56]),
            (56.0, [150, 28, 60]),
        ],
        range_c,
    )
}

/// Blue-violet where rock was carved, ochre where sediment settled.
fn erosion_color(change_m: f32) -> [u8; 3] {
    ramp(
        &[
            (-1.0, [86, 24, 120]),
            (-0.55, [70, 96, 190]),
            (-0.15, [168, 198, 214]),
            (0.0, [232, 230, 222]),
            (0.25, [232, 196, 120]),
            (1.0, [176, 92, 34]),
        ],
        change_m.signum() * (change_m.abs() / 2000.0).min(1.0).sqrt(),
    )
}

/// Strahler orders from pale streams to deep blue rivers.
pub fn river_order_color(order: f32) -> [u8; 3] {
    ramp(
        &[(1.0, [150, 206, 238]), (2.0, [92, 166, 226]), (3.0, [40, 112, 206]), (5.0, [18, 44, 140])],
        order,
    )
}

/// Soft tint telling neighboring catchments apart.
pub fn basin_color(id: u32) -> [u8; 3] {
    let t = (id as f32 * 0.618_034).fract();
    let base = ramp(
        &[
            (0.0, [214, 200, 172]),
            (0.25, [196, 208, 176]),
            (0.5, [216, 190, 178]),
            (0.75, [190, 198, 200]),
            (1.0, [222, 212, 160]),
        ],
        t,
    );
    scale_rgb(base, 0.92 + 0.14 * (id as f32 * 0.754_877_7).fract())
}

/// Discreet land for the ocean layers.
pub fn muted_land_color(elevation_m: f32) -> [u8; 3] {
    lerp_rgb([58, 62, 66], [128, 128, 126], (elevation_m / 4500.0).max(0.0).sqrt())
}

pub fn temperature_color(t: f32) -> [u8; 3] {
    ramp(
        &[
            (0.0, [48, 56, 168]),
            (0.25, [56, 152, 226]),
            (0.48, [96, 198, 146]),
            (0.70, [238, 212, 86]),
            (0.86, [238, 122, 52]),
            (1.0, [186, 32, 36]),
        ],
        ((t + 30.0) / 65.0).clamp(0.0, 1.0),
    )
}

pub fn moisture_color(m: f32, is_land: bool) -> [u8; 3] {
    if !is_land {
        return [20, 48, 86];
    }
    ramp(
        &[
            (0.0, [214, 178, 118]),
            (0.25, [182, 184, 106]),
            (0.50, [94, 168, 112]),
            (0.75, [44, 138, 156]),
            (1.0, [26, 78, 158]),
        ],
        m,
    )
}

pub fn wind_speed_color(speed_ms: f32, is_land: bool) -> [u8; 3] {
    let sn = (speed_ms / 22.0).clamp(0.0, 1.0);
    let mut c = ramp(
        &[
            (0.0, [16, 30, 66]),
            (0.22, [24, 108, 164]),
            (0.45, [46, 194, 178]),
            (0.70, [242, 206, 78]),
            (0.88, [238, 114, 64]),
            (1.0, [218, 48, 118]),
        ],
        sn,
    );
    if is_land {
        c = scale_rgb(c, 1.12);
    } else {
        c = scale_rgb(c, 0.88);
    }
    c
}

pub fn pressure_color(pressure_hpa: f32, is_land: bool) -> [u8; 3] {
    let pn = ((pressure_hpa - 986.0) / 52.0).clamp(0.0, 1.0);
    let mut c = ramp(
        &[
            (0.0, [56, 38, 158]),
            (0.25, [48, 114, 218]),
            (0.46, [112, 184, 196]),
            (0.54, [212, 218, 202]),
            (0.74, [244, 178, 68]),
            (1.0, [198, 54, 48]),
        ],
        pn,
    );
    if is_land {
        c = scale_rgb(c, 1.06);
    } else {
        c = scale_rgb(c, 0.90);
    }
    c
}

/// Computes the base cartographic RGB color for cell `i` on the requested layer.
pub fn cell_color(world: &WorldSnapshot, i: usize, layer: RenderLayer) -> [u8; 3] {
    let h = world.elevation.elevation_m[i];
    // Temperature & moisture layers show the displayed season; the others use annual means.
    let climate = match layer {
        RenderLayer::Temperature | RenderLayer::Moisture => &world.climate,
        _ => &world.annual_climate,
    };
    let t = climate.temperature_c[i];
    let m = climate.moisture[i];

    match layer {
        RenderLayer::Physical => {
            if h <= 0.0 {
                let depth_t = (h / -5500.0).clamp(0.0, 1.0);
                let ocean = ramp(
                    &[
                        (0.0, [58, 146, 184]),
                        (0.14, [34, 106, 154]),
                        (0.45, [19, 64, 114]),
                        (1.0, [8, 26, 58]),
                    ],
                    depth_t,
                );
                // Sea ice follows the displayed season.
                lerp_rgb(ocean, SEA_ICE_COLOR, sea_ice_cover(world.climate.temperature_c[i]))
            } else {
                let mut c = biome_color(world.surface.cells[i].biome);
                // Subtle sandy coastline blend near sea level
                if h < 120.0 && t > 2.0 {
                    let shore = 1.0 - (h / 120.0);
                    c = lerp_rgb(c, [194, 180, 140], shore * 0.35);
                }
                // Subtle elevation brightening / alpine rock blend
                if h > 1800.0 && h <= 3400.0 {
                    let rock_t = ((h - 1800.0) / 1600.0).clamp(0.0, 1.0);
                    c = lerp_rgb(c, [132, 124, 116], rock_t * 0.45);
                }
                c
            }
        }
        RenderLayer::Elevation => {
            if h <= 0.0 {
                let d = (h / -6500.0).clamp(0.0, 1.0);
                ramp(
                    &[
                        (0.0, [88, 174, 206]),
                        (0.18, [44, 120, 172]),
                        (0.55, [18, 62, 118]),
                        (1.0, [7, 22, 54]),
                    ],
                    d,
                )
            } else {
                let e = (h / 5500.0).clamp(0.0, 1.0);
                ramp(
                    &[
                        (0.0, [76, 146, 86]),
                        (0.18, [142, 178, 96]),
                        (0.40, [212, 194, 122]),
                        (0.65, [176, 128, 84]),
                        (0.85, [132, 110, 102]),
                        (1.0, [246, 248, 252]),
                    ],
                    e,
                )
            }
        }
        RenderLayer::Plates => {
            let mut c = plate_palette(
                world.tectonics.plate_id[i],
                world.tectonics.is_continental[i],
            );
            // Subtle oceanic crust age shading (young ridge brighter, old abyss darker)
            if !world.tectonics.is_continental[i] {
                let age_shade = 1.16 - 0.34 * world.tectonics.crust_age[i];
                c = scale_rgb(c, age_shade);
            } else {
                // Subtle ancient paleo-relief / thickened crust shading on continents
                let thick_t = ((world.tectonics.crust_thickness_km[i] - 32.0) / 30.0).clamp(0.0, 1.0);
                c = lerp_rgb(c, [142, 104, 78], thick_t * 0.45);
            }

            let s = world.tectonics.boundary_stress[i].abs();
            let sh = world.tectonics.shear_stress[i];
            let trench = (-world.tectonics.trench_depth_m[i] / 3000.0).clamp(0.0, 1.0);
            let orog = (world.tectonics.orogeny_lift_m[i] / 3000.0).clamp(0.0, 1.0);
            let hs = (world.tectonics.hotspot_lift_m[i] / 2800.0).clamp(0.0, 1.0);

            match world.tectonics.boundary_type[i] {
                BoundaryType::Collision if orog > 0.12 || s > 0.14 => {
                    // Continent-continent collision -> vivid crimson
                    c = lerp_rgb(c, [239, 68, 68], (orog.max(s) * 0.90).clamp(0.0, 0.90));
                }
                BoundaryType::SubductionContinental | BoundaryType::SubductionOceanic => {
                    if trench > 0.12 {
                        // Deep oceanic trench -> vivid violet
                        c = lerp_rgb(c, [139, 92, 246], (trench * 0.95).clamp(0.0, 0.92));
                    } else if orog > 0.14 {
                        // Volcanic arc / Andean cordillera -> vivid orange
                        c = lerp_rgb(c, [249, 115, 22], (orog * 0.90).clamp(0.0, 0.88));
                    }
                }
                BoundaryType::MidOceanRidge if s > 0.12 || orog > 0.14 => {
                    // Mid-ocean spreading ridge -> electric cyan
                    c = lerp_rgb(c, [34, 211, 238], (s.max(orog) * 0.90).clamp(0.0, 0.90));
                }
                BoundaryType::ContinentalRift if s > 0.12 || trench > 0.10 => {
                    // Continental rift -> warm yellow-amber
                    c = lerp_rgb(c, [234, 179, 8], (s.max(trench) * 0.88).clamp(0.0, 0.86));
                }
                BoundaryType::Transform if sh > 0.18 => {
                    // Transform strike-slip fault -> lime green
                    c = lerp_rgb(c, [163, 230, 53], (sh * 0.85).clamp(0.0, 0.85));
                }
                _ => {}
            }

            // Crisp discrete mantle plume hotspot peaks (no blurry streaks!)
            if hs > 0.28 {
                let peak = ((hs - 0.28) / 0.72).clamp(0.0, 1.0);
                c = lerp_rgb(c, [254, 240, 138], peak * 0.95);
            }
            c
        }
        RenderLayer::Winds => wind_speed_color(world.atmo_ocean.wind_speed_ms[i], h > 0.0),
        RenderLayer::Pressure => pressure_color(world.atmo_ocean.pressure_hpa[i], h > 0.0),
        RenderLayer::Temperature => temperature_color(t),
        RenderLayer::Moisture => moisture_color(m, h > 0.0),
        RenderLayer::Biomes => biome_color(world.surface.cells[i].biome),
        RenderLayer::Currents if h <= 0.0 => {
            current_color(world.ocean.heat_anomaly_c[i], world.ocean.current[i].length())
        }
        RenderLayer::SeaSurface if h <= 0.0 => sst_color(world.climate.temperature_c[i]),
        RenderLayer::Currents | RenderLayer::SeaSurface => muted_land_color(h),
        RenderLayer::Precipitation if h > 0.0 => precipitation_color(precipitation_mm(m)),
        RenderLayer::ThermalRange if h > 0.0 => thermal_range_color(climate.thermal_range_c[i]),
        RenderLayer::Erosion if h > 0.0 => erosion_color(h - world.raw_elevation.elevation_m[i]),
        RenderLayer::Hydrology if h > 0.0 => {
            let basin = basin_color(world.rivers.basin[i]);
            match world.hydro.landform[i] {
                Landform::None => basin,
                Landform::AlluvialPlain => lerp_rgb(basin, ALLUVIAL_COLOR, 0.80),
                Landform::Delta => lerp_rgb(basin, DELTA_MAP_COLOR, 0.85),
                Landform::SaltFlat => [255, 252, 246],
                Landform::GlacialValley => lerp_rgb(basin, GLACIAL_COLOR, 0.60),
                Landform::Fjord => [104, 126, 206],
            }
        }
        RenderLayer::Geology => {
            let worn = world.raw_elevation.elevation_m[i] - h;
            rock_map_color(world_core::rock::bed_at(world.geology.suite[i], worn).unwrap_or(Rock::Gneiss))
        }
        RenderLayer::Koppen if h > 0.0 => koppen_color(world.surface.cells[i].koppen),
        RenderLayer::Soils if h > 0.0 => soil_color(world.surface.cells[i].soil),
        RenderLayer::Vegetation if h > 0.0 => vegetation_color(&world.surface.cells[i]),
        RenderLayer::Cryosphere if h > 0.0 => cryosphere_color(&world.surface.cells[i]),
        RenderLayer::Cryosphere => {
            let months = climate.cycle[i].warmth_c.map(|d| t + d);
            let coldest = months.iter().copied().fold(f32::MAX, f32::min);
            let warmest = months.iter().copied().fold(f32::MIN, f32::max);
            sea_ice_color(coldest, warmest)
        }
        RenderLayer::Reefs if h <= 0.0 => {
            let reef = world.surface.reef[i];
            reef_color(reef, reef * f32::from(h > -200.0), world.surface.sediment_mg_l[i])
        }
        RenderLayer::Reefs => muted_land_color(h),
        RenderLayer::Koppen
        | RenderLayer::Soils
        | RenderLayer::Vegetation
        | RenderLayer::Precipitation
        | RenderLayer::ThermalRange
        | RenderLayer::Hydrology
        | RenderLayer::Erosion => PLAIN_SEA_COLOR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_of_a_legend_can_be_told_apart() {
        for legend in legends() {
            assert!(legend.items.len() > 2);
            for (k, (a, name)) in legend.items.iter().enumerate() {
                for (b, other) in &legend.items[..k] {
                    let gap: i32 = (0..3).map(|c| (i32::from(a[c]) - i32::from(b[c])).pow(2)).sum();
                    // Snow, glaciers & sea ice are all white.
                    assert!(gap > 40, "{}: {name} looks like {other}", legend.layer);
                }
            }
        }
    }
}
