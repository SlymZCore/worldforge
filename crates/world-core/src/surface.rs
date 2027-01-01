//! What covers the ground: climate class, permanent snow, permafrost, plants, soil & biome.
//!
//! Everything derives from the monthly temperature & rain of a point ([`Site`]), with published
//! rules rather than thresholds on annual means. The same functions serve the cells of the
//! simulation, the pixels of the maps and the inspector, so that all three agree.

use crate::math::smoothstep;
use crate::state::YearCycle;
use serde::{Deserialize, Serialize};

const DAYS_PER_MONTH: f32 = 30.44;
/// Snow melted by a day one degree above freezing (mm of water).
const MELT_MM_PER_DEGREE_DAY: f32 = 4.0;
/// Yearly evaporation demand per degree of biotemperature (Holdridge, mm).
const HOLDRIDGE_PET_MM: f32 = 58.93;

/// Declares a class with its French label, in display order.
macro_rules! classes {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident = $label:literal,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[repr(u8)]
        pub enum $name { $($(#[$vdoc])* $variant,)* }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            pub fn label_fr(self) -> &'static str {
                match self { $(Self::$variant => $label,)* }
            }
        }
    };
}

classes! {
    /// Köppen-Geiger climate classes.
    Koppen {
        Af = "Équatorial humide",
        Am = "Tropical de mousson",
        Aw = "Tropical à hiver sec (savane)",
        As = "Tropical à été sec",
        BWh = "Désertique chaud",
        BWk = "Désertique froid",
        BSh = "Semi-aride chaud",
        BSk = "Semi-aride froid",
        Csa = "Méditerranéen à été chaud",
        Csb = "Méditerranéen à été tempéré",
        Csc = "Méditerranéen à été froid",
        Cwa = "Subtropical à hiver sec",
        Cwb = "Tempéré d'altitude à hiver sec",
        Cwc = "Tempéré froid à hiver sec",
        Cfa = "Subtropical humide",
        Cfb = "Océanique tempéré",
        Cfc = "Océanique froid",
        Dsa = "Continental à été chaud et sec",
        Dsb = "Continental à été tempéré et sec",
        Dsc = "Subarctique à été sec",
        Dsd = "Subarctique extrême à été sec",
        Dwa = "Continental de mousson à été chaud",
        Dwb = "Continental de mousson à été tempéré",
        Dwc = "Subarctique à hiver sec",
        Dwd = "Subarctique extrême à hiver sec",
        Dfa = "Continental humide à été chaud",
        Dfb = "Continental humide à été tempéré",
        Dfc = "Subarctique",
        Dfd = "Subarctique extrême",
        ET = "Toundra",
        EF = "Glacial",
    }
}

classes! {
    /// Biomes, after Whittaker & Holdridge.
    Biome {
        DeepOcean = "Océan profond",
        ShallowOcean = "Plateau continental",
        SeaIce = "Banquise",
        CoralReef = "Récif corallien",
        PolarIce = "Calotte glaciaire",
        PolarDesert = "Désert polaire",
        Tundra = "Toundra",
        BorealForest = "Taïga (Forêt boréale)",
        TemperateGrassland = "Steppe / Prairie tempérée",
        TemperateForest = "Forêt tempérée",
        TemperateRainforest = "Forêt pluviale tempérée",
        Mediterranean = "Maquis méditerranéen",
        SubtropicalForest = "Forêt subtropicale humide",
        ColdDesert = "Désert froid",
        SubtropicalDesert = "Désert aride",
        XericShrubland = "Brousse semi-aride",
        Savanna = "Savane",
        TropicalSeasonalForest = "Forêt tropicale sèche",
        TropicalRainforest = "Forêt tropicale humide",
        Mangrove = "Mangrove",
        AlpineMeadow = "Pelouse alpine",
        AlpineRock = "Haute montagne rocheuse",
        AlpineSnow = "Neiges éternelles",
    }
}

classes! {
    /// Soils, after the World Reference Base.
    Soil {
        /// No soil under permanent ice
        Ice = "Glace (sans sol)",
        Cryosol = "Cryosol (sol gelé)",
        Leptosol = "Leptosol (mince, rocheux)",
        Andosol = "Andosol (volcanique)",
        Fluvisol = "Fluvisol (alluvions)",
        Histosol = "Histosol (tourbe)",
        Gleysol = "Gleysol (engorgé)",
        Podzol = "Podzol (acide, conifères)",
        Luvisol = "Luvisol (lessivé, fertile)",
        Cambisol = "Cambisol (brun, jeune)",
        Chernozem = "Chernozem (terre noire)",
        Kastanozem = "Kastanozem (steppe sèche)",
        RedLuvisol = "Luvisol rouge (méditerranéen)",
        Acrisol = "Acrisol (subtropical acide)",
        Ferralsol = "Ferralsol (latérite)",
        Lixisol = "Lixisol (savane)",
        Calcisol = "Calcisol (désertique)",
        Arenosol = "Arénosol (sable)",
        Solonchak = "Solontchak (salé)",
    }
}

classes! {
    /// Share of the ground that stays frozen all year long.
    Permafrost {
        None = "Absent",
        /// 10-50 %
        Sporadic = "Sporadique",
        /// 50-90 %
        Discontinuous = "Discontinu",
        /// Over 90 %
        Continuous = "Continu",
    }
}

/// Climate & ground of one point of land.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub elev_m: f32,
    /// Annual means
    pub temp_c: f32,
    pub rain_mm: f32,
    pub cycle: YearCycle,
    /// Rise over run
    pub slope: f32,
    /// How mountainous the country is, in `[0, 1]`, like the shares of the ground below.
    pub alpine: f32,
    pub alluvium: f32,
    pub delta: f32,
    pub salt: f32,
    pub sand: f32,
    /// Fresh lava, still bare
    pub lava: f32,
    /// Weathered volcanic ash
    pub ash: f32,
}

/// What covers a point of land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub koppen: Koppen,
    pub biome: Biome,
    pub soil: Soil,
    pub permafrost: Permafrost,
    /// More snow falls in a year than can melt.
    pub permanent_snow: bool,
    /// Depth thawed in summer above the permafrost (m).
    pub active_layer_m: f32,
    /// Shares of the ground under trees, and under grass, moss & shrubs.
    pub trees: f32,
    pub grass: f32,
    /// Plant growth (g of dry matter per m2 and year).
    pub productivity: f32,
    /// Rain over evaporation demand: below 1, the climate is dry.
    pub humidity: f32,
}

/// Degree-days above freezing in a month of mean temperature `t`. Days vary around the mean, so
/// that a month slightly below freezing still has some thaw.
#[inline]
fn thaw_degree_days(t: f32) -> f32 {
    // Close to the mean positive part of a normal law of deviation 4.5 deg C, without its tail
    const REACH_C: f32 = 8.0;
    // Both are worked out, or eight climates could not be at once.
    let (mild, warm) = ((t + REACH_C).powi(2) / (4.0 * REACH_C), t.max(0.0));
    let warm = if t.abs() < REACH_C { mild } else { warm };
    DAYS_PER_MONTH * warm
}

/// Snow that falls in a pair of months, minus what could melt there, from the temperature & the rain of each (mm of water).
#[inline]
fn snow_kept_mm(t: f32, rain_mm: f32) -> f32 {
    let snow = rain_mm * (1.0 - smoothstep(-1.0, 3.5, t));
    2.0 * (snow - MELT_MM_PER_DEGREE_DAY * thaw_degree_days(t))
}

impl Site {
    #[inline]
    fn months(&self) -> [f32; 6] {
        self.cycle.warmth_c.map(|d| self.temp_c + d)
    }

    /// Rain of each month (mm).
    #[inline]
    fn rains(&self) -> [f32; 6] {
        self.cycle.rain.map(|r| r * self.rain_mm)
    }

    /// Yearly snowfall minus the melt it could undergo (mm of water), if it were `warmer_c`.
    pub fn snow_balance_mm(&self, warmer_c: f32) -> f32 {
        let (t, r) = (self.months(), self.rains());
        (0..6)
            .map(|k| snow_kept_mm(t[k] + warmer_c, r[k]))
            .sum()
    }

    /// Altitude above which snow lasts all year in this climate (m), 0 at sea level.
    pub fn snowline_m(&self, lapse_c_per_km: f32) -> f32 {
        // The warmer, the less snow: look for the warming that just melts it all.
        let (mut low, mut high) = (-80.0f32, 80.0f32);
        for _ in 0..18 {
            let mid = 0.5 * (low + high);
            if self.snow_balance_mm(mid) > 0.0 { low = mid } else { high = mid }
        }
        (self.elev_m.max(0.0) - 0.5 * (low + high) / lapse_c_per_km * 1000.0).max(0.0)
    }

    /// `snowline_m` of several points at once, for hardly more than one of them.
    pub fn snowlines_m<const N: usize>(sites: &[Self; N], lapse_c_per_km: f32) -> [f32; N] {
        let t: [[f32; N]; 6] = std::array::from_fn(|k| std::array::from_fn(|n| sites[n].months()[k]));
        let r: [[f32; N]; 6] = std::array::from_fn(|k| std::array::from_fn(|n| sites[n].rains()[k]));
        let (mut low, mut high) = ([-80.0f32; N], [80.0f32; N]);
        for _ in 0..18 {
            let (mut mid, mut balance) = ([0.0f32; N], [0.0f32; N]);
            for n in 0..N {
                mid[n] = 0.5 * (low[n] + high[n]);
            }
            for k in 0..6 {
                for n in 0..N {
                    balance[n] += snow_kept_mm(t[k][n] + mid[n], r[k][n]);
                }
            }
            for n in 0..N {
                (low[n], high[n]) = if balance[n] > 0.0 { (mid[n], high[n]) } else { (low[n], mid[n]) };
            }
        }
        std::array::from_fn(|n| (sites[n].elev_m.max(0.0) - 0.5 * (low[n] + high[n]) / lapse_c_per_km * 1000.0).max(0.0))
    }

    /// Köppen-Geiger class, with the thresholds of Peel et al. (2007): 0 deg C between C & D, and
    /// polar climates first as in Kottek et al. (2006).
    pub fn koppen(&self) -> Koppen {
        use Koppen::*;
        let (t, r) = (self.months(), self.rains());
        let coldest = t.iter().copied().fold(f32::MAX, f32::min);
        let warmest = t.iter().copied().fold(f32::MIN, f32::max);
        if warmest < 10.0 {
            return if warmest < 0.0 { EF } else { ET };
        }

        let half = |v: &[f32; 6], north: bool| if north { [v[3], v[4], v[5]] } else { [v[0], v[1], v[2]] };
        let sum = |v: [f32; 3]| v[0] + v[1] + v[2];
        let north_summer = sum(half(&t, true)) >= sum(half(&t, false));
        let (summer, winter) = (half(&r, north_summer), half(&r, !north_summer));
        let min = |v: [f32; 3]| v[0].min(v[1]).min(v[2]);
        let max = |v: [f32; 3]| v[0].max(v[1]).max(v[2]);

        let year = self.rain_mm;
        let summer_share = sum(summer) / (sum(summer) + sum(winter)).max(1e-6);
        let need = 2.0 * self.temp_c
            + if summer_share >= 0.7 {
                28.0
            } else if summer_share <= 0.3 {
                0.0
            } else {
                14.0
            };
        if year < 10.0 * need {
            return match (year < 5.0 * need, self.temp_c >= 18.0) {
                (true, true) => BWh,
                (true, false) => BWk,
                (false, true) => BSh,
                (false, false) => BSk,
            };
        }

        if coldest >= 18.0 {
            let driest = min(summer).min(min(winter));
            return if driest >= 60.0 {
                Af
            } else if driest >= 100.0 - year / 25.0 {
                Am
            } else if min(summer) < min(winter) {
                As
            } else {
                Aw
            };
        }

        let dry_summer = min(summer) < 40.0 && min(summer) < max(winter) / 3.0;
        let dry_winter = min(winter) < max(summer) / 10.0;
        let (dry_summer, dry_winter) =
            if dry_summer && dry_winter { (summer_share < 0.5, summer_share >= 0.5) } else { (dry_summer, dry_winter) };
        // Months come in pairs: at least four above 10 degrees means two pairs.
        let summer_kind = if warmest >= 22.0 {
            0
        } else if t.iter().filter(|&&t| t >= 10.0).count() >= 2 {
            1
        } else if coldest < -38.0 {
            3
        } else {
            2
        };
        match (coldest > 0.0, dry_summer, dry_winter) {
            (true, true, _) => [Csa, Csb, Csc, Csc][summer_kind],
            (true, _, true) => [Cwa, Cwb, Cwc, Cwc][summer_kind],
            (true, ..) => [Cfa, Cfb, Cfc, Cfc][summer_kind],
            (false, true, _) => [Dsa, Dsb, Dsc, Dsd][summer_kind],
            (false, _, true) => [Dwa, Dwb, Dwc, Dwd][summer_kind],
            (false, ..) => [Dfa, Dfb, Dfc, Dfd][summer_kind],
        }
    }

    /// Permafrost from the frost number of Nelson & Outcalt (1987), which weighs the cold of
    /// winter against the heat of summer, and the depth that thaws every summer (m).
    fn permafrost(&self) -> (Permafrost, f32) {
        let (t, r) = (self.months(), self.rains());
        let (mut thaw, mut frost, mut snow_mm) = (0.0f32, 0.0f32, 0.0f32);
        for k in 0..6 {
            thaw += 2.0 * thaw_degree_days(t[k]);
            frost += 2.0 * thaw_degree_days(-t[k]);
            snow_mm += 2.0 * r[k] * (1.0 - smoothstep(-1.0, 3.5, t[k]));
        }
        // Moss & litter keep the heat of summer out of the ground (n-factor of boreal lands), and
        // snow keeps it warmer than the air of winter.
        thaw *= 0.55;
        frost *= 1.0 - 0.5 * smoothstep(20.0, 250.0, snow_mm);
        let number = frost.sqrt() / (frost.sqrt() + thaw.sqrt()).max(1e-6);
        let kind = if number >= 0.667 {
            Permafrost::Continuous
        } else if number >= 0.6 {
            Permafrost::Discontinuous
        } else if number >= 0.5 {
            Permafrost::Sporadic
        } else {
            Permafrost::None
        };
        // Stefan's law, with the usual constant of wet mineral soils
        (kind, if kind == Permafrost::None { 0.0 } else { 0.035 * thaw.sqrt() })
    }

    pub fn surface(&self) -> Surface {
        let (t, r) = (self.months(), self.rains());
        let koppen = self.koppen();
        let permanent_snow = self.snow_balance_mm(0.0) > 0.0;
        let (permafrost, active_layer_m) = self.permafrost();

        // Plants neither grow in the cold nor in extreme heat.
        let biotemperature = t.iter().map(|t| t.clamp(0.0, 30.0)).sum::<f32>() / 6.0;
        let humidity = self.rain_mm / (HOLDRIDGE_PET_MM * biotemperature).max(60.0);
        let warmest = t.iter().copied().fold(f32::MIN, f32::max);
        // Months with less rain (mm) than twice their temperature are dry (Gaussen).
        let dry_months = 2.0 * (0..6).filter(|&k| r[k] < 2.0 * t[k]).count() as f32;

        // Growth is limited by either heat or water (Miami model, Lieth 1975).
        let by_heat = 3000.0 / (1.0 + (1.315 - 0.119 * self.temp_c).exp());
        let by_water = 3000.0 * (1.0 - (-0.000_664 * self.rain_mm).exp());
        // Little takes root on cliffs, salt, moving sand & fresh lava.
        let barren = smoothstep(0.7, 1.4, self.slope)
            .max(self.salt)
            .max(0.9 * self.sand)
            .max(0.8 * self.lava);
        let hold = if permanent_snow { 0.0 } else { 1.0 - barren };
        let productivity = by_heat.min(by_water) * smoothstep(0.0, 6.0, warmest) * hold;
        // In deserts, roots spread wide and plants stand far apart.
        let cover = (1.0 - (-productivity / 350.0).exp()) * smoothstep(0.0, 0.35, humidity);
        // Trees need a warm month, and enough water to outlast the dry season.
        let trees = (0.95
            * smoothstep(9.0, 12.5, warmest)
            * smoothstep(0.30, 0.95, humidity + 0.25 * self.alluvium)
            * (1.0 - 0.55 * smoothstep(4.0, 10.0, dry_months))
            * hold)
            .min(cover);

        let mut out = Surface {
            koppen,
            biome: Biome::Tundra,
            soil: Soil::Cambisol,
            permafrost,
            permanent_snow,
            active_layer_m,
            trees,
            grass: cover - trees,
            productivity,
            humidity,
        };
        out.biome = self.biome(&out, warmest, biotemperature);
        out.soil = self.soil(&out);
        out
    }

    fn biome(&self, s: &Surface, warmest: f32, biotemperature: f32) -> Biome {
        use Koppen::*;
        if s.permanent_snow {
            return if self.elev_m > 2100.0 { Biome::AlpineSnow } else { Biome::PolarIce };
        }
        let coldest = self.temp_c + self.cycle.warmth_c.iter().copied().fold(f32::MAX, f32::min);
        if self.delta > 0.4 && self.elev_m < 15.0 && coldest >= 18.0 {
            return Biome::Mangrove;
        }
        let grassland = if self.temp_c >= 17.0 { Biome::Savanna } else { Biome::TemperateGrassland };
        match s.koppen {
            EF | ET if self.elev_m > 2000.0 => {
                if warmest < 4.5 { Biome::AlpineRock } else { Biome::AlpineMeadow }
            }
            EF => Biome::PolarDesert,
            ET if s.grass < 0.25 => Biome::PolarDesert,
            ET => Biome::Tundra,
            BWh => Biome::SubtropicalDesert,
            BWk => Biome::ColdDesert,
            BSh => Biome::XericShrubland,
            BSk => Biome::TemperateGrassland,
            Af => Biome::TropicalRainforest,
            Am if self.rain_mm >= 2000.0 => Biome::TropicalRainforest,
            Am => Biome::TropicalSeasonalForest,
            Aw | As if self.rain_mm >= 1100.0 && s.trees >= 0.5 => Biome::TropicalSeasonalForest,
            Aw | As => Biome::Savanna,
            Csa | Csb => Biome::Mediterranean,
            _ if s.trees < 0.45 => grassland,
            Dsc | Dsd | Dwc | Dwd | Dfc | Dfd => Biome::BorealForest,
            // Holdridge's boreal belt reaches into the mildest continental climates.
            Dsa | Dsb | Dwa | Dwb | Dfa | Dfb if biotemperature < 6.0 => Biome::BorealForest,
            Dsa | Dsb | Dwa | Dwb | Dfa | Dfb => Biome::TemperateForest,
            _ if self.temp_c >= 17.0 => Biome::SubtropicalForest,
            _ if self.rain_mm >= 1800.0 => Biome::TemperateRainforest,
            _ => Biome::TemperateForest,
        }
    }

    /// Local causes first (ice, salt, ash, cliffs, frost, sand, silt, bogs), then climate & plants.
    fn soil(&self, s: &Surface) -> Soil {
        use Koppen::*;
        let flat = self.slope < 0.03 && self.alpine < 0.3;
        if s.permanent_snow {
            Soil::Ice
        } else if self.salt > 0.4 {
            Soil::Solonchak
        } else if self.ash.max(self.lava) > 0.35 {
            Soil::Andosol
        } else if self.slope > 0.55 || (self.alpine > 0.6 && self.elev_m > 2600.0) {
            Soil::Leptosol
        } else if s.permafrost >= Permafrost::Discontinuous {
            Soil::Cryosol
        } else if self.sand > 0.4 {
            Soil::Arenosol
        } else if self.alluvium.max(self.delta) > 0.4 {
            Soil::Fluvisol
        } else if flat && self.temp_c < 8.0 && s.humidity > 2.6 {
            Soil::Histosol
        } else {
            match s.koppen {
                ET | EF if self.elev_m > 1500.0 => Soil::Leptosol,
                ET | EF => Soil::Gleysol,
                BWh | BWk => Soil::Calcisol,
                BSk => Soil::Kastanozem,
                BSh => Soil::Lixisol,
                Af | Am => Soil::Ferralsol,
                Aw | As if self.rain_mm >= 1500.0 => Soil::Ferralsol,
                Aw | As => Soil::Lixisol,
                Csa | Csb => Soil::RedLuvisol,
                Dsc | Dsd | Dwc | Dwd | Dfc | Dfd => Soil::Podzol,
                _ if s.trees < 0.45 => Soil::Chernozem,
                _ if s.biome == Biome::BorealForest => Soil::Podzol,
                _ if self.temp_c >= 16.0 => Soil::Acrisol,
                _ if self.temp_c < 4.0 => Soil::Podzol,
                _ if self.slope > 0.10 || self.rain_mm > 1300.0 => Soil::Cambisol,
                _ => Soil::Luvisol,
            }
        }
    }
}

impl PartialOrd for Permafrost {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some((*self as u8).cmp(&(*other as u8)))
    }
}

/// Climate in which a biome feels at home.
#[derive(Clone, Copy, Debug)]
pub struct Home {
    pub temp_c: f32,
    pub rain_mm: f32,
    pub cycle: YearCycle,
}

impl Home {
    /// Index of moisture that gives this rain, see `state::precipitation_mm`.
    pub fn moisture(&self) -> f32 {
        (self.rain_mm / 3600.0).powf(1.0 / 1.9)
    }
}

impl Biome {
    /// Those that the user may paint. The page knows them by the names of the variants.
    pub const PAINTED: [Self; 12] = [
        Self::PolarIce, Self::Tundra, Self::BorealForest, Self::TemperateForest, Self::TemperateGrassland, Self::ColdDesert,
        Self::Mediterranean, Self::SubtropicalDesert, Self::XericShrubland, Self::Savanna, Self::TropicalSeasonalForest, Self::TropicalRainforest,
    ];

    /// A climate that makes this biome on even ground, in either hemisphere. None for those of the sea & of heights.
    pub fn home(self, north: bool) -> Option<Home> {
        const EVEN: [f32; 6] = [1.0 / 12.0; 6];
        // From the heart of winter to that of summer
        const WET_WINTER: [f32; 6] = [0.14, 0.14, 0.12, 0.05, 0.03, 0.02];
        const WET_SUMMER: [f32; 6] = [0.01, 0.01, 0.02, 0.12, 0.16, 0.18];
        const SHORT_DROUGHT: [f32; 6] = [0.015, 0.02, 0.045, 0.12, 0.14, 0.16];
        let (temp_c, rain_mm, swing_c, mut rain) = match self {
            Self::PolarIce => (-18.0, 400.0, 12.0, EVEN),
            Self::Tundra => (-7.0, 350.0, 13.0, EVEN),
            Self::BorealForest => (0.0, 550.0, 16.0, EVEN),
            Self::TemperateForest => (10.0, 900.0, 9.0, EVEN),
            Self::TemperateGrassland => (9.0, 260.0, 14.0, EVEN),
            Self::ColdDesert => (8.0, 90.0, 14.0, EVEN),
            Self::Mediterranean => (15.5, 650.0, 8.5, WET_WINTER),
            Self::SubtropicalDesert => (26.0, 40.0, 7.0, EVEN),
            Self::XericShrubland => (22.0, 420.0, 6.0, EVEN),
            Self::Savanna => (25.0, 950.0, 3.0, WET_SUMMER),
            Self::TropicalSeasonalForest => (26.0, 1600.0, 2.0, SHORT_DROUGHT),
            Self::TropicalRainforest => (26.5, 2800.0, 1.0, EVEN),
            _ => return None,
        };
        let mut warmth_c = YearCycle::PHASES.map(|p| p * swing_c);
        if !north {
            rain.reverse();
            warmth_c.reverse();
        }
        Some(Home { temp_c, rain_mm, cycle: YearCycle { warmth_c, rain } })
    }
}

/// How well corals would grow in shallow water, in `[0, 1]`: they want 18 to ~32 deg C all year
/// round, clear water and no cold upwelling.
pub fn reef_suitability(coldest_c: f32, warmest_c: f32, sediment_mg_l: f32, upwelling: f32) -> f32 {
    smoothstep(17.5, 20.5, coldest_c)
        * (1.0 - smoothstep(32.0, 35.0, warmest_c))
        * (1.0 - smoothstep(4.0, 12.0, sediment_mg_l))
        * (1.0 - smoothstep(0.35, 0.8, upwelling))
}

/// Light that corals get at a depth (m), in `[0, 1]`: most reefs stop around 50 m.
#[inline]
pub fn reef_light(depth_m: f32) -> f32 {
    1.0 - smoothstep(30.0, 65.0, depth_m)
}

/// Biome of a point of the sea, from its annual mean temperature.
pub fn sea_biome(elev_m: f32, temp_c: f32, reef: f32) -> Biome {
    if temp_c < -2.2 {
        Biome::SeaIce
    } else if reef > 0.5 {
        Biome::CoralReef
    } else if elev_m > -500.0 {
        Biome::ShallowOcean
    } else {
        Biome::DeepOcean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Climate given by the 12 months from January, in the northern hemisphere.
    fn station(elev_m: f32, t: [f32; 12], mm: [f32; 12]) -> Site {
        // Real seasons lag behind the sun, unlike those of the simulation: pair months by warmth.
        let mut by_warmth: Vec<usize> = (0..12).collect();
        by_warmth.sort_by(|&a, &b| t[a].total_cmp(&t[b]));
        let temp_c = t.iter().sum::<f32>() / 12.0;
        let rain_mm = mm.iter().sum::<f32>();
        let mut cycle = YearCycle::EVEN;
        for k in 0..6 {
            let (a, b) = (by_warmth[2 * k], by_warmth[2 * k + 1]);
            cycle.warmth_c[k] = 0.5 * (t[a] + t[b]) - temp_c;
            cycle.rain[k] = 0.5 * (mm[a] + mm[b]) / rain_mm;
        }
        Site { elev_m, temp_c, rain_mm, cycle, slope: 0.01, alpine: 0.0, alluvium: 0.0, delta: 0.0, salt: 0.0, sand: 0.0, lava: 0.0, ash: 0.0 }
    }

    #[test]
    fn snow_lines_are_the_same_one_by_one() {
        let sites: [Site; 64] = std::array::from_fn(|k| {
            let year = std::array::from_fn(|m| (m as f32 - 5.5).abs() * -0.05 * (k * 53 % 97) as f32);
            let site = station(90.0 * k as f32, year, std::array::from_fn(|m| (m * k % 7) as f32));
            Site { temp_c: 1.1 * k as f32 - 40.0, rain_mm: (k * 37 % 11) as f32 * 150.0, ..site }
        });
        assert_eq!(Site::snowlines_m(&sites, 6.5), sites.map(|s| s.snowline_m(6.5)));
    }

    /// Rounded climate normals of real places
    #[test]
    fn biomes_are_at_home_in_their_climate() {
        for biome in Biome::PAINTED {
            for north in [true, false] {
                let h = biome.home(north).unwrap();
                let site = Site { elev_m: 200.0, temp_c: h.temp_c, rain_mm: h.rain_mm, cycle: h.cycle, slope: 0.0, alpine: 0.0, alluvium: 0.0, delta: 0.0, salt: 0.0, sand: 0.0, lava: 0.0, ash: 0.0 };
                assert_eq!(site.surface().biome, biome);
                assert!((crate::state::precipitation_mm(h.moisture()) - h.rain_mm).abs() < 0.01 * h.rain_mm);
            }
        }
    }

    #[test]
    fn real_places_get_their_climate_and_biome() {
        let cases = [
            ("Singapour", Koppen::Af, Biome::TropicalRainforest, Soil::Ferralsol,
                station(15.0, [26.5, 27.1, 27.5, 28.0, 28.3, 28.3, 27.9, 27.9, 27.6, 27.6, 27.0, 26.4], [235., 113., 170., 155., 171., 131., 155., 149., 170., 155., 250., 333.])),
            ("Bamako", Koppen::Aw, Biome::Savanna, Soil::Lixisol,
                station(380.0, [25.1, 27.8, 30.6, 32.0, 31.5, 29.0, 26.8, 26.0, 26.6, 27.6, 26.6, 25.2], [1., 1., 3., 20., 55., 135., 220., 290., 195., 65., 4., 1.])),
            ("Le Caire", Koppen::BWh, Biome::SubtropicalDesert, Soil::Calcisol,
                station(23.0, [14.0, 15.1, 17.6, 21.5, 24.9, 27.4, 28.0, 27.9, 26.3, 23.8, 19.2, 15.1], [5., 4., 4., 1., 1., 0., 0., 0., 0., 1., 3., 6.])),
            ("Oulan-Bator", Koppen::BSk, Biome::TemperateGrassland, Soil::Kastanozem,
                station(1300.0, [-15.6, -11.0, -4.0, 5.5, 13.0, 18.5, 20.5, 18.3, 11.5, 3.0, -7.0, -13.0], [2., 2., 3., 8., 14., 48., 66., 62., 26., 7., 5., 3.])),
            ("Athènes", Koppen::Csa, Biome::Mediterranean, Soil::RedLuvisol,
                station(70.0, [9.3, 9.8, 11.7, 15.5, 20.2, 24.6, 27.0, 26.6, 23.3, 18.3, 14.4, 11.1], [57., 47., 41., 31., 23., 11., 6., 6., 25., 48., 57., 69.])),
            ("Paris", Koppen::Cfb, Biome::TemperateForest, Soil::Luvisol,
                station(75.0, [4.9, 5.6, 8.8, 11.5, 15.2, 18.3, 20.5, 20.3, 16.9, 13.0, 8.3, 5.5], [51., 41., 48., 52., 63., 50., 62., 53., 48., 62., 51., 58.])),
            ("Moscou", Koppen::Dfb, Biome::TemperateForest, Soil::Luvisol,
                station(150.0, [-6.5, -6.7, -1.0, 6.7, 13.2, 17.0, 19.2, 17.0, 11.3, 5.6, -1.2, -5.2], [52., 41., 35., 37., 49., 80., 85., 82., 68., 71., 55., 52.])),
            ("Kiruna", Koppen::Dfc, Biome::BorealForest, Soil::Podzol,
                station(420.0, [-12.4, -12.0, -8.3, -2.5, 4.0, 10.0, 13.3, 11.0, 6.0, -0.9, -7.0, -10.6], [30., 25., 26., 27., 34., 49., 86., 74., 49., 47., 42., 34.])),
            // On the edge of Dfc, yet deep in the taiga
            ("Fairbanks", Koppen::Dfb, Biome::BorealForest, Soil::Cryosol,
                station(130.0, [-22.2, -18.4, -11.7, 0.6, 9.7, 15.9, 17.1, 13.6, 7.4, -3.7, -15.6, -20.1], [15., 11., 6., 8., 15., 35., 55., 48., 28., 21., 17., 16.])),
            ("Barrow", Koppen::ET, Biome::Tundra, Soil::Cryosol,
                station(10.0, [-25.0, -25.7, -24.8, -16.7, -6.1, 1.9, 5.0, 3.9, -0.1, -8.0, -17.3, -22.3], [4., 4., 3., 5., 7., 9., 24., 27., 18., 11., 6., 4.])),
            ("Vostok", Koppen::EF, Biome::AlpineSnow, Soil::Ice,
                station(3490.0, [-32.0, -44.0, -58.0, -65.0, -66.0, -65.0, -67.0, -68.0, -66.0, -57.0, -43.0, -32.0], [2.0; 12])),
        ];
        for (name, koppen, biome, soil, site) in cases {
            let s = site.surface();
            assert_eq!(s.koppen, koppen, "{name}: {s:?}");
            assert_eq!(s.biome, biome, "{name}: {s:?}");
            assert_eq!(s.soil, soil, "{name}: {s:?}");
            assert!(s.trees >= 0.0 && s.grass >= 0.0 && s.trees + s.grass <= 1.0, "{name}: {s:?}");
        }
    }

    #[test]
    fn snowline_and_permafrost_match_known_places() {
        // Zermatt area, brought to 1600 m
        let alps = station(1600.0, [-4.0, -3.5, 0.0, 3.5, 8.0, 11.5, 14.0, 13.5, 10.0, 5.5, 0.0, -3.5], [110.0; 12]);
        assert!((2500.0..3500.0).contains(&alps.snowline_m(6.5)), "{}", alps.snowline_m(6.5));
        // Quito
        let andes = station(2850.0, [14.0; 12], [90.0; 12]);
        assert!((4300.0..5600.0).contains(&andes.snowline_m(6.5)), "{}", andes.snowline_m(6.5));
        // What lies above the line is covered, what lies below is not.
        let line = alps.snowline_m(6.5);
        let at = |h: f32| Site { elev_m: h, temp_c: alps.temp_c - (h - 1600.0) * 0.0065, ..alps }.surface();
        assert!(at(line + 60.0).permanent_snow && !at(line - 60.0).permanent_snow);

        // Yakutsk: as warm in July as Paris, yet frozen underneath.
        let yakutsk = station(100.0, [-37.0, -33.0, -19.0, -4.0, 8.0, 16.5, 19.5, 15.5, 6.0, -8.0, -27.0, -37.0], [9., 8., 7., 8., 20., 35., 39., 37., 31., 18., 16., 10.]);
        assert_eq!(yakutsk.surface().permafrost, Permafrost::Continuous);
        let warm = station(100.0, [5.0; 12], [60.0; 12]);
        assert_eq!(warm.surface().permafrost, Permafrost::None);
    }

    #[test]
    fn southern_summers_are_told_from_northern_ones() {
        let athens = station(70.0, [9.3, 9.8, 11.7, 15.5, 20.2, 24.6, 27.0, 26.6, 23.3, 18.3, 14.4, 11.1], [57., 47., 41., 31., 23., 11., 6., 6., 25., 48., 57., 69.]);
        let mut south = athens;
        south.cycle.warmth_c.reverse();
        south.cycle.rain.reverse();
        assert_eq!(south.koppen(), athens.koppen());
    }

    #[test]
    fn corals_need_warm_clear_shallow_water() {
        assert!(reef_suitability(24.0, 29.0, 0.5, 0.0) > 0.95);
        assert_eq!(reef_suitability(15.0, 26.0, 0.5, 0.0), 0.0);
        assert_eq!(reef_suitability(25.0, 29.0, 40.0, 0.0), 0.0);
        assert_eq!(reef_suitability(24.0, 29.0, 0.5, 1.0), 0.0);
        assert!(reef_light(10.0) == 1.0 && reef_light(80.0) == 0.0);
    }
}
