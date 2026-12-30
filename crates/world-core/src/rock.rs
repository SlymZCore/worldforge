//! Rocks of the crust & mantle: what they look like, how they wear and the landforms they leave.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RockFamily {
    Plutonic,
    Volcanic,
    Detrital,
    Chemical,
    Metamorphic,
    /// Loose ground, not yet turned into rock.
    Loose,
    Mantle,
}

impl RockFamily {
    pub fn label_fr(self) -> &'static str {
        match self {
            Self::Plutonic => "Magmatique plutonique",
            Self::Volcanic => "Magmatique volcanique",
            Self::Detrital => "Sédimentaire détritique",
            Self::Chemical => "Sédimentaire chimique ou biologique",
            Self::Metamorphic => "Métamorphique",
            Self::Loose => "Dépôt meuble",
            Self::Mantle => "Manteau",
        }
    }
}

/// Properties of a rock.
#[derive(Clone, Copy, Debug)]
pub struct RockInfo {
    pub label: &'static str,
    pub family: RockFamily,
    /// Fresh face of a cliff.
    pub color: [u8; 3],
    /// How fast running water, ice & frost wear it: 1 for an ordinary sandstone.
    pub erodibility: f32,
    /// Steepest slope that holds (rise over run).
    pub talus: f32,
    /// How well rain dissolves it, in `[0, 1]`.
    pub solubility: f32,
    pub looks: &'static str,
    pub landforms: &'static str,
}

macro_rules! rocks {
    ($($name:ident: $family:ident, $label:literal, $color:expr, $erod:literal, $talus:literal, $sol:literal, $looks:literal, $forms:literal;)*) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[repr(u8)]
        pub enum Rock { #[default] $($name,)* }

        impl Rock {
            pub const ALL: &'static [Rock] = &[$(Rock::$name,)*];

            pub fn info(self) -> &'static RockInfo {
                &INFO[self as usize]
            }
        }

        static INFO: &[RockInfo] = &[$(RockInfo {
            label: $label, family: RockFamily::$family, color: $color, erodibility: $erod, talus: $talus,
            solubility: $sol, looks: $looks, landforms: $forms,
        },)*];
    };
}

// Name: family, label, color, erodibility, stable slope, solubility, looks, landforms
rocks! {
    Granite: Plutonic, "Granite", [186, 164, 152], 0.42, 1.55, 0.0, "Gros grains roses, gris et noirs", "Dômes, pains de sucre, chaos de boules et tors";
    Granodiorite: Plutonic, "Granodiorite", [166, 162, 158], 0.45, 1.50, 0.0, "Gris clair moucheté de noir", "Grandes parois lisses et dômes";
    Diorite: Plutonic, "Diorite", [122, 124, 124], 0.45, 1.45, 0.0, "Poivre et sel, gris foncé", "Crêtes massives";
    Gabbro: Plutonic, "Gabbro", [82, 88, 86], 0.42, 1.50, 0.0, "Gros grains vert-noir", "Reliefs sombres et lourds";
    Syenite: Plutonic, "Syénite", [178, 142, 128], 0.45, 1.50, 0.0, "Rose à brun, sans quartz", "Massifs circulaires";
    Basalt: Volcanic, "Basalte", [74, 70, 72], 0.62, 1.60, 0.0, "Noir, compact, en prismes", "Trapps en gradins, orgues, planèzes";
    Dolerite: Volcanic, "Dolérite", [88, 86, 80], 0.45, 1.60, 0.0, "Gris-noir, brun rouille en surface", "Dykes en murailles, sills en corniche";
    Andesite: Volcanic, "Andésite", [128, 116, 112], 0.72, 1.35, 0.0, "Gris violacé à cristaux clairs", "Cônes des arcs volcaniques";
    Dacite: Volcanic, "Dacite", [156, 146, 138], 0.75, 1.40, 0.0, "Gris clair", "Dômes et aiguilles de lave";
    Rhyolite: Volcanic, "Rhyolite", [198, 160, 142], 0.65, 1.40, 0.0, "Rose à crème, rubanée", "Dômes et coulées épaisses";
    Phonolite: Volcanic, "Phonolite / Trachyte", [142, 146, 134], 0.55, 1.60, 0.0, "Gris-vert, en dalles sonores", "Sucs et necks isolés";
    Obsidian: Volcanic, "Obsidienne", [74, 70, 74], 0.80, 1.20, 0.0, "Verre noir brillant", "Coulées vitreuses";
    Tuff: Volcanic, "Tuf volcanique", [206, 188, 156], 2.30, 1.20, 0.0, "Cendre soudée, beige et tendre", "Cheminées de fées, ravins";
    Ignimbrite: Volcanic, "Ignimbrite", [202, 152, 122], 1.20, 1.60, 0.0, "Rosée, ponces aplaties", "Plateaux et canyons étroits";
    Scoria: Volcanic, "Scories", [122, 66, 50], 2.60, 0.65, 0.0, "Rouge-brun, criblées de bulles", "Petits cônes de cendre";
    Conglomerate: Detrital, "Conglomérat", [168, 138, 112], 0.90, 1.45, 0.05, "Galets cimentés", "Piliers et falaises arrondies";
    RedSandstone: Detrital, "Grès rouge", [186, 98, 66], 0.95, 1.50, 0.0, "Rouge brique, lits entrecroisés", "Mésas, buttes, arches et canyons";
    Sandstone: Detrital, "Grès", [206, 176, 128], 0.95, 1.45, 0.0, "Sable cimenté, jaune à ocre", "Corniches, cuestas et chaos rocheux";
    Siltstone: Detrital, "Siltite", [166, 128, 104], 1.70, 0.85, 0.0, "Brun rougeâtre, en plaquettes", "Pentes en gradins";
    Shale: Detrital, "Argilite / Schiste argileux", [104, 102, 104], 2.30, 0.60, 0.0, "Gris-noir, feuilletée", "Pentes douces et dépressions";
    Clay: Detrital, "Argile", [156, 128, 122], 3.00, 0.45, 0.0, "Plastique, grise, rouge ou verte", "Badlands, glissements de terrain";
    Flysch: Detrital, "Flysch", [148, 142, 122], 1.40, 0.95, 0.05, "Alternance serrée de grès et d'argile", "Versants rubanés, instables";
    Limestone: Chemical, "Calcaire", [202, 196, 176], 0.70, 1.75, 0.85, "Blanc-gris, en bancs", "Falaises, gorges, grottes, dolines, pitons";
    Dolomite: Chemical, "Dolomie", [212, 194, 168], 0.58, 1.85, 0.45, "Crème, ruiniforme", "Tours et parois verticales";
    Chalk: Chemical, "Craie", [236, 234, 222], 1.50, 1.90, 0.75, "Blanche et tendre, lits de silex", "Falaises côtières, vallées sèches";
    Marl: Chemical, "Marne", [170, 168, 152], 2.20, 0.60, 0.40, "Gris bleuté, argile et calcaire", "Combes, ravines (roubines)";
    Chert: Chemical, "Radiolarite / Silex", [142, 74, 62], 0.40, 1.40, 0.0, "Rouge sombre, en lits minces très durs", "Crêtes en lame";
    IronFormation: Chemical, "Fer rubané", [128, 58, 48], 0.38, 1.50, 0.0, "Rubans rouges et gris acier", "Longues crêtes ferrugineuses";
    Gypsum: Chemical, "Gypse", [226, 220, 208], 3.00, 1.00, 1.0, "Blanc nacré, rayable à l'ongle", "Dolines, collines ravinées";
    RockSalt: Chemical, "Sel gemme", [224, 206, 204], 4.00, 0.90, 1.0, "Translucide, blanc à rose", "Diapirs et dômes de sel";
    Coal: Chemical, "Charbon", [58, 55, 54], 2.40, 0.80, 0.0, "Noir, en veines", "Veines sombres entre les grès";
    Reef: Chemical, "Calcaire récifal", [226, 216, 190], 0.80, 1.60, 0.80, "Coraux fossiles", "Barres et pitons";
    Slate: Metamorphic, "Ardoise", [92, 100, 114], 0.95, 1.25, 0.0, "Bleu-gris, en feuillets", "Crêtes dentelées, éboulis en plaques";
    Schist: Metamorphic, "Micaschiste", [138, 134, 122], 1.05, 1.10, 0.0, "Brillant, plissé, argenté", "Versants lourds et ravinés";
    Gneiss: Metamorphic, "Gneiss", [156, 146, 140], 0.45, 1.50, 0.0, "Rubans clairs et sombres", "Hautes crêtes et boucliers rabotés";
    Migmatite: Metamorphic, "Migmatite", [172, 148, 138], 0.45, 1.50, 0.0, "Volutes roses et noires", "Socle profond mis à nu";
    Quartzite: Metamorphic, "Quartzite", [216, 202, 192], 0.28, 1.75, 0.0, "Blanc à rosé, très dur", "Barres et crêtes résiduelles";
    Marble: Metamorphic, "Marbre", [232, 230, 226], 0.75, 1.60, 0.70, "Blanc, veiné", "Parois claires, karst alpin";
    Amphibolite: Metamorphic, "Amphibolite", [74, 86, 80], 0.48, 1.45, 0.0, "Vert-noir", "Barres sombres dans le socle";
    Greenstone: Metamorphic, "Roches vertes", [92, 118, 98], 0.60, 1.35, 0.0, "Anciennes laves verdies", "Ceintures de collines";
    Serpentinite: Metamorphic, "Serpentinite", [78, 112, 92], 1.30, 0.95, 0.0, "Verte, luisante, écailleuse", "Terrains nus et instables";
    Eclogite: Metamorphic, "Éclogite", [112, 96, 92], 0.38, 1.50, 0.0, "Grenats rouges sur fond vert", "Lentilles très dures";
    Granulite: Metamorphic, "Granulite", [120, 108, 104], 0.42, 1.50, 0.0, "Sombre, à grenats", "Croûte profonde";
    Alluvium: Loose, "Alluvions", [178, 160, 124], 3.20, 0.40, 0.0, "Sable, limon et graviers", "Plaines et terrasses";
    Sand: Loose, "Sable", [224, 186, 124], 3.50, 0.62, 0.0, "Grains blonds roulés par le vent", "Dunes";
    Till: Loose, "Moraine", [146, 138, 126], 2.60, 0.65, 0.0, "Blocs et argile mêlés", "Moraines, drumlins";
    Ooze: Loose, "Boues pélagiques", [148, 132, 112], 3.50, 0.30, 0.1, "Argile rouge et calcaire fin", "Plaines abyssales";
    Peridotite: Mantle, "Péridotite", [112, 128, 72], 0.80, 1.30, 0.0, "Vert olive, dense", "Manteau, rarement en surface";
    Wadsleyite: Mantle, "Zone de transition (wadsleyite)", [74, 116, 132], 1.0, 1.0, 0.0, "Olivine comprimée", "410 à 660 km";
    Bridgmanite: Mantle, "Manteau inférieur (bridgmanite)", [146, 72, 40], 1.0, 1.0, 0.0, "Silicate très dense", "660 à 2 890 km";
    OuterCore: Mantle, "Noyau externe (fer liquide)", [236, 142, 44], 1.0, 1.0, 0.0, "Fer et nickel en fusion", "Source du champ magnétique";
    InnerCore: Mantle, "Noyau interne (fer solide)", [255, 226, 150], 1.0, 1.0, 0.0, "Fer cristallisé", "Centre de la planète";
}

/// Rock provinces: which pile of rocks lies under a region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Suite {
    #[default]
    Shield,
    SandstonePlatform,
    CarbonatePlatform,
    ChalkBasin,
    CoalBasin,
    EvaporiteBasin,
    FoldBelt,
    MetamorphicCore,
    Batholith,
    OldMassif,
    VolcanicArc,
    FloodBasalt,
    Rift,
    Ophiolite,
    OceanFloor,
}

pub const SUITES: usize = 15;

impl Suite {
    pub const ALL: [Suite; SUITES] = [
        Self::Shield, Self::SandstonePlatform, Self::CarbonatePlatform, Self::ChalkBasin, Self::CoalBasin,
        Self::EvaporiteBasin, Self::FoldBelt, Self::MetamorphicCore, Self::Batholith, Self::OldMassif,
        Self::VolcanicArc, Self::FloodBasalt, Self::Rift, Self::Ophiolite, Self::OceanFloor,
    ];

    pub fn label_fr(self) -> &'static str {
        match self {
            Self::Shield => "Bouclier ancien",
            Self::SandstonePlatform => "Plateforme gréseuse",
            Self::CarbonatePlatform => "Plateforme calcaire",
            Self::ChalkBasin => "Bassin crayeux",
            Self::CoalBasin => "Bassin houiller",
            Self::EvaporiteBasin => "Bassin à évaporites",
            Self::FoldBelt => "Chaîne plissée",
            Self::MetamorphicCore => "Cœur métamorphique",
            Self::Batholith => "Batholite granitique",
            Self::OldMassif => "Massif ancien",
            Self::VolcanicArc => "Arc volcanique",
            Self::FloodBasalt => "Trapps basaltiques",
            Self::Rift => "Fossé d'effondrement",
            Self::Ophiolite => "Suture à ophiolites",
            Self::OceanFloor => "Croûte océanique",
        }
    }

    /// Beds from the top down, with their thickness (m). Crystalline provinces have bodies of rock
    /// rather than beds.
    pub fn beds(self) -> &'static [(Rock, f32)] {
        use Rock::*;
        match self {
            Self::Shield => &[
                (Gneiss, 260.0), (Granite, 420.0), (Greenstone, 160.0), (IronFormation, 60.0), (Gneiss, 300.0),
                (Migmatite, 380.0), (Amphibolite, 110.0), (Granite, 700.0), (Syenite, 200.0), (Gneiss, 600.0),
            ],
            Self::SandstonePlatform => &[
                (RedSandstone, 130.0), (Siltstone, 60.0), (Sandstone, 90.0), (Shale, 110.0), (RedSandstone, 160.0),
                (Clay, 50.0), (Limestone, 80.0), (Siltstone, 90.0), (Sandstone, 140.0), (Conglomerate, 60.0),
                (Shale, 180.0), (Dolomite, 120.0), (Sandstone, 200.0), (Shale, 160.0), (Quartzite, 180.0),
            ],
            Self::CarbonatePlatform => &[
                (Limestone, 170.0), (Marl, 80.0), (Limestone, 110.0), (Dolomite, 130.0), (Marl, 120.0),
                (Reef, 90.0), (Limestone, 210.0), (Shale, 90.0), (Dolomite, 180.0), (Gypsum, 40.0),
                (Limestone, 260.0), (Sandstone, 120.0), (Shale, 200.0),
            ],
            Self::ChalkBasin => &[
                (Chalk, 150.0), (Marl, 35.0), (Chalk, 90.0), (Clay, 60.0), (Sandstone, 45.0), (Marl, 70.0),
                (Limestone, 100.0), (Clay, 90.0), (Limestone, 140.0), (Marl, 160.0), (Dolomite, 120.0), (Sandstone, 200.0),
            ],
            Self::CoalBasin => &[
                (Sandstone, 70.0), (Shale, 60.0), (Coal, 4.0), (Siltstone, 50.0), (Sandstone, 90.0), (Coal, 8.0),
                (Shale, 80.0), (Conglomerate, 40.0), (Coal, 4.0), (Siltstone, 70.0), (Sandstone, 110.0),
                (Shale, 130.0), (Coal, 4.0), (Limestone, 120.0), (Shale, 220.0), (Sandstone, 220.0),
            ],
            Self::EvaporiteBasin => &[
                (Clay, 90.0), (Gypsum, 50.0), (Siltstone, 80.0), (RedSandstone, 90.0), (Gypsum, 70.0), (Marl, 60.0),
                (RockSalt, 180.0), (Dolomite, 90.0), (Clay, 110.0), (RockSalt, 320.0), (Dolomite, 160.0), (Sandstone, 220.0),
            ],
            Self::FoldBelt => &[
                (Limestone, 230.0), (Marl, 130.0), (Flysch, 260.0), (Dolomite, 240.0), (Shale, 150.0),
                (Limestone, 280.0), (Chert, 50.0), (Marl, 180.0), (Limestone, 200.0), (Gypsum, 60.0),
                (Dolomite, 320.0), (Conglomerate, 120.0), (Quartzite, 160.0), (Slate, 400.0),
            ],
            Self::MetamorphicCore => &[
                (Schist, 340.0), (Gneiss, 420.0), (Marble, 140.0), (Schist, 260.0), (Quartzite, 130.0),
                (Amphibolite, 140.0), (Gneiss, 560.0), (Eclogite, 70.0), (Migmatite, 520.0), (Granite, 700.0),
            ],
            Self::Batholith => &[
                (Granodiorite, 620.0), (Granite, 900.0), (Dolerite, 40.0), (Granodiorite, 500.0), (Diorite, 420.0),
                (Granite, 800.0), (Gabbro, 500.0),
            ],
            Self::OldMassif => &[
                (Slate, 240.0), (Quartzite, 90.0), (Schist, 280.0), (Granite, 420.0), (Slate, 180.0),
                (Quartzite, 70.0), (Greenstone, 120.0), (Marble, 60.0), (Granite, 600.0), (Gneiss, 700.0),
            ],
            Self::VolcanicArc => &[
                (Andesite, 180.0), (Tuff, 90.0), (Dacite, 110.0), (Ignimbrite, 130.0), (Andesite, 200.0),
                (Tuff, 120.0), (Rhyolite, 120.0), (Obsidian, 8.0), (Conglomerate, 90.0), (Andesite, 300.0),
                (Diorite, 700.0), (Granodiorite, 800.0),
            ],
            Self::FloodBasalt => &[
                (Basalt, 85.0), (Scoria, 14.0), (Basalt, 60.0), (Clay, 10.0), (Basalt, 110.0), (Tuff, 22.0),
                (Basalt, 75.0), (Scoria, 12.0), (Basalt, 130.0), (Clay, 14.0), (Basalt, 160.0), (Dolerite, 90.0),
                (Basalt, 400.0), (Sandstone, 200.0),
            ],
            Self::Rift => &[
                (Basalt, 90.0), (Tuff, 70.0), (Clay, 60.0), (Phonolite, 110.0), (Conglomerate, 100.0),
                (Basalt, 120.0), (Siltstone, 120.0), (Rhyolite, 90.0), (RockSalt, 60.0), (Sandstone, 220.0), (Gneiss, 900.0),
            ],
            Self::Ophiolite => &[
                (Serpentinite, 260.0), (Peridotite, 320.0), (Gabbro, 300.0), (Dolerite, 180.0), (Basalt, 180.0),
                (Chert, 60.0), (Flysch, 300.0), (Serpentinite, 160.0), (Eclogite, 100.0), (Schist, 500.0),
            ],
            Self::OceanFloor => &[
                (Ooze, 220.0), (Chert, 60.0), (Limestone, 90.0), (Basalt, 700.0), (Dolerite, 1300.0), (Gabbro, 4200.0),
            ],
        }
    }

    /// [`Self::beds`] with the thickness they really reached: some basins sank for long, others hardly,
    /// so that a formation may be four times as thick as another of the same kind.
    pub fn formations(self) -> impl Iterator<Item = (Rock, f32)> {
        self.beds().iter().enumerate().map(move |(k, &(rock, thick))| {
            let mut v = (self as u32 * 97 + k as u32 + 1).wrapping_mul(0x9E37_79B1);
            v = (v ^ (v >> 15)).wrapping_mul(0x2C1B_3C6D);
            v ^= v >> 13;
            let luck = (v >> 8) as f32 / (1u32 << 24) as f32;
            // Seams of coal & glass stay thin.
            let factor = if thick < 20.0 { 1.0 } else { 0.42 * 5.2f32.powf(luck) };
            (rock, thick * factor)
        })
    }

    /// How much the beds are crumpled, in `[0, 1]`.
    pub fn folding(self) -> f32 {
        match self {
            Self::FoldBelt => 1.0,
            Self::MetamorphicCore | Self::Ophiolite => 0.85,
            Self::OldMassif => 0.6,
            Self::Shield | Self::Batholith => 0.35,
            Self::VolcanicArc | Self::Rift => 0.15,
            _ => 0.04,
        }
    }

    /// How clearly beds show in its walls, in `[0, 1]`: granite has none.
    pub fn bedding(self) -> f32 {
        match self {
            Self::Shield | Self::Batholith => 0.05,
            Self::MetamorphicCore | Self::Ophiolite => 0.35,
            Self::OldMassif | Self::VolcanicArc => 0.5,
            Self::Rift | Self::FloodBasalt => 0.8,
            _ => 1.0,
        }
    }
}

/// Rock under the beds, at a depth below the ground, in a crust of given thickness (km).
pub fn deep_rock(depth_km: f32, crust_km: f32, continental: bool, radius_km: f32) -> Rock {
    // Depths of the shells of the Earth, in proportion to the radius
    let shell = depth_km / radius_km;
    if depth_km < crust_km {
        return match (continental, depth_km / crust_km) {
            (true, t) if t < 0.22 => Rock::Granite,
            (true, t) if t < 0.42 => Rock::Gneiss,
            (true, t) if t < 0.62 => Rock::Diorite,
            (true, t) if t < 0.85 => Rock::Granulite,
            (true, _) => Rock::Gabbro,
            (false, t) if t < 0.35 => Rock::Dolerite,
            (false, _) => Rock::Gabbro,
        };
    }
    match shell {
        s if s < 410.0 / 6371.0 => Rock::Peridotite,
        s if s < 660.0 / 6371.0 => Rock::Wadsleyite,
        s if s < 2890.0 / 6371.0 => Rock::Bridgmanite,
        s if s < 5150.0 / 6371.0 => Rock::OuterCore,
        _ => Rock::InnerCore,
    }
}

/// Beds of older cover, now eroded, repeat above the present top of the pile over this height (m).
const COVER_M: f32 = 600.0;
const STEP_M: f32 = 4.0;
const STEPS: usize = 1500;

/// Rock of a pile at a depth below its reference level (m); `None` under its last bed.
#[inline]
pub fn bed_at(suite: Suite, depth_m: f32) -> Option<Rock> {
    let k = (wrap(suite, depth_m) / STEP_M) as usize;
    piles()[suite as usize].get(k).copied()
}

/// Depth in the pile, above which the first beds repeat.
#[inline]
fn wrap(suite: Suite, depth_m: f32) -> f32 {
    let depth = depth_m + COVER_M;
    if depth >= 0.0 { depth } else { depth.rem_euclid(repeat_m(suite)) }
}

fn repeat_m(suite: Suite) -> f32 {
    suite.formations().take(5).map(|b| b.1).sum()
}

fn build_pile(suite: Suite) -> Vec<Rock> {
    suite.formations().flat_map(|(rock, thick)| std::iter::repeat_n(rock, (thick / STEP_M).round() as usize)).collect()
}

/// What `RockTables::get` & `piles` give, for the graphics card.
pub fn card_tables() -> (RockTables, Vec<Vec<Rock>>) {
    let t = RockTables::get();
    (RockTables { sums: t.sums.clone(), repeat: t.repeat }, piles().to_vec())
}

#[cfg(feature = "kernel")]
extern "C" {
    fn wf_table(k: u32) -> usize;
}

#[cfg(feature = "kernel")]
fn piles() -> &'static [Vec<Rock>] {
    unsafe { &*(wf_table(1) as *const Vec<Vec<Rock>>) }
}

#[cfg(not(feature = "kernel"))]
fn piles() -> &'static [Vec<Rock>] {
    static ALL: std::sync::OnceLock<Vec<Vec<Rock>>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| Suite::ALL.iter().map(|&s| build_pile(s)).collect())
}

/// Average properties of the rocks met over a height, so that beds thinner than what a pixel sees
/// blend instead of flickering.
#[derive(Clone, Copy, Debug)]
pub struct Blend {
    pub color: [f32; 3],
    pub erodibility: f32,
    pub talus: f32,
}

/// Running sums of [`Blend`] down each pile.
pub struct RockTables {
    sums: Vec<Vec<[f32; 5]>>,
    repeat: [f32; SUITES],
}

impl RockTables {
    #[cfg(feature = "kernel")]
    pub fn get() -> &'static Self {
        unsafe { &*(wf_table(0) as *const Self) }
    }

    #[cfg(not(feature = "kernel"))]
    pub fn get() -> &'static Self {
        static TABLES: std::sync::OnceLock<RockTables> = std::sync::OnceLock::new();
        TABLES.get_or_init(|| {
            let sums = Suite::ALL.iter().map(|&s| {
                let pile = &piles()[s as usize];
                let mut sum = [0.0f32; 5];
                let mut out = vec![sum];
                // The last bed goes on below, down to the basement.
                for k in 0..STEPS {
                    let r = pile.get(k).copied().unwrap_or(Rock::Gneiss).info();
                    let c = r.color.map(f32::from);
                    for (s, v) in sum.iter_mut().zip([c[0], c[1], c[2], r.erodibility, r.talus]) {
                        *s += v;
                    }
                    out.push(sum);
                }
                out
            });
            Self { sums: sums.collect(), repeat: Suite::ALL.map(repeat_m) }
        })
    }

    /// Mean over `span_m` around a depth in the pile.
    #[inline]
    pub fn blend(&self, suite: Suite, depth_m: f32, span_m: f32) -> Blend {
        let sums = &self.sums[suite as usize];
        let mut depth = depth_m + COVER_M;
        if depth < 0.0 {
            depth = depth.rem_euclid(self.repeat[suite as usize]);
        }
        let half = (0.5 * span_m).max(0.5 * STEP_M);
        let at = |d: f32| {
            let p = (d / STEP_M).clamp(0.0, STEPS as f32 - 0.01);
            let k = p as usize;
            let t = p - k as f32;
            let (a, b) = (&sums[k], &sums[k + 1]);
            (p, std::array::from_fn::<f32, 5, _>(|i| a[i] + (b[i] - a[i]) * t))
        };
        let depth = depth.min(STEPS as f32 * STEP_M - STEP_M);
        let ((p0, a), (p1, b)) = (at(depth - half), at(depth + half));
        let inv = 1.0 / (p1 - p0).max(1e-3);
        let m: [f32; 5] = std::array::from_fn(|i| (b[i] - a[i]) * inv);
        Blend { color: [m[0], m[1], m[2]], erodibility: m[3], talus: m[4] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rock_of_the_crust_is_found_somewhere() {
        let mut found: Vec<Rock> = Suite::ALL.iter().flat_map(|s| s.beds().iter().map(|b| b.0)).collect();
        // Loose deposits are laid by rivers, wind & ice; deep rocks lie under the beds.
        found.extend([Rock::Alluvium, Rock::Sand, Rock::Till]);
        found.extend((0..6371).map(|d| deep_rock(d as f32, 35.0, true, 6371.0)));
        for r in Rock::ALL {
            assert!(found.contains(r), "{r:?} lies nowhere");
        }
    }

    #[test]
    fn hard_rocks_wear_slower_and_stand_steeper() {
        let i = |r: Rock| r.info();
        assert!(i(Rock::Quartzite).erodibility < i(Rock::Sandstone).erodibility);
        assert!(i(Rock::Sandstone).erodibility < i(Rock::Clay).erodibility);
        assert!(i(Rock::Limestone).talus > 2.0 * i(Rock::Shale).talus);
    }

    #[test]
    fn blends_match_the_beds_they_cover() {
        let t = RockTables::get();
        for s in Suite::ALL {
            // Depth of the middle of the first bed
            let (rock, thick) = s.formations().next().unwrap();
            let mid = 0.5 * thick - COVER_M;
            assert_eq!(bed_at(s, mid), Some(rock));
            assert!((t.blend(s, mid, 4.0).erodibility - rock.info().erodibility).abs() < 1e-2);
            // Eroded cover repeats the first beds.
            assert!(bed_at(s, -5000.0).is_some());
            let whole = t.blend(s, 0.0, 800.0);
            assert!((0.2..4.0).contains(&whole.erodibility) && whole.talus > 0.3);
        }
        assert_eq!(bed_at(Suite::ChalkBasin, 6000.0), None);
    }
}
