//! City-state identity is stable independently of the enabled stock draw pool.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum CityStateCategory {
    Scientific,
    Religious,
    Trade,
    Cultural,
    Militaristic,
    Industrial,
}
impl CityStateCategory {
    pub fn district(self) -> c6_core::DistrictKind {
        use c6_core::DistrictKind;
        match self {
            Self::Scientific => DistrictKind::Campus,
            Self::Religious => DistrictKind::HolySite,
            Self::Trade => DistrictKind::CommercialHub,
            Self::Cultural => DistrictKind::TheaterSquare,
            Self::Militaristic => DistrictKind::Encampment,
            Self::Industrial => DistrictKind::IndustrialZone,
        }
    }

    pub const ALL: [Self; 6] = [
        Self::Scientific,
        Self::Religious,
        Self::Trade,
        Self::Cultural,
        Self::Militaristic,
        Self::Industrial,
    ];
}

/// One tier of the 1/3/6 envoy schedule. Diplomatic Quarter buildings
/// receive their tier across all six categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnvoyBuilding {
    Category(CityStateCategory, u8),
    Consulate,
    Chancery,
}
impl EnvoyBuilding {
    pub(crate) fn stock(key: &str, worship: bool) -> Option<Self> {
        use CityStateCategory::*;
        let (category, tier) = match key {
            "library" => (Scientific, 1),
            "university" => (Scientific, 2),
            "research_lab" => (Scientific, 3),
            "amphitheater" => (Cultural, 1),
            "museum_art" | "museum_artifact" => (Cultural, 2),
            "broadcast_center" => (Cultural, 3),
            "shrine" => (Religious, 1),
            "temple" => (Religious, 2),
            _ if worship => (Religious, 3),
            "market" | "lighthouse" => (Trade, 1),
            "bank" | "shipyard" => (Trade, 2),
            "stock_exchange" | "seaport" => (Trade, 3),
            "workshop" => (Industrial, 1),
            "factory" => (Industrial, 2),
            "coal_power_plant" | "oil_power_plant" | "nuclear_power_plant" => (Industrial, 3),
            "barracks" | "basilikoi_paides" | "stable" => (Militaristic, 1),
            "armory" => (Militaristic, 2),
            "military_academy" => (Militaristic, 3),
            "consulate" => return Some(Self::Consulate),
            "chancery" => return Some(Self::Chancery),
            _ => return None,
        };
        Some(Self::Category(category, tier))
    }
}

macro_rules! identities {
    ($($id:ident, $name:literal, $category:ident;)+) => {
        #[repr(u8)]
        #[derive(Clone,Copy,Debug,PartialEq,Eq,Hash,Serialize,Deserialize)]
        pub enum CityState { $($id,)+ }
        impl CityState {
            pub const ALL:[Self;48]=[$(Self::$id,)+];
            pub const fn name(self)->&'static str {
                match self { $(Self::$id=>$name,)+ }
            }
            pub const fn category(self)->CityStateCategory{
                match self { $(Self::$id=>CityStateCategory::$category,)+ }
            }
        }
    };
}

// Display names include the stock replacements for Jakarta, Lisbon,
// Palenque, Antioch and Babylon.
identities! {
    Akkad,"Akkad",Militaristic;
    Anshan,"Anshan",Scientific;
    Antananarivo,"Antananarivo",Cultural;
    Armagh,"Armagh",Religious;
    Auckland,"Auckland",Industrial;
    Ayutthaya,"Ayutthaya",Cultural;
    BandarBrunei,"Bandar Brunei",Trade;
    Bologna,"Bologna",Scientific;
    Brussels,"Brussels",Industrial;
    BuenosAires,"Buenos Aires",Industrial;
    Caguana,"Caguana",Cultural;
    Cahokia,"Cahokia",Trade;
    Cardiff,"Cardiff",Industrial;
    Chinguetti,"Chinguetti",Religious;
    Fez,"Fez",Scientific;
    Geneva,"Geneva",Scientific;
    Granada,"Granada",Militaristic;
    Hattusa,"Hattusa",Scientific;
    HongKong,"Hong Kong",Industrial;
    Hunza,"Hunza",Trade;
    Jerusalem,"Jerusalem",Religious;
    Johannesburg,"Johannesburg",Industrial;
    Kabul,"Kabul",Militaristic;
    Kandy,"Kandy",Religious;
    Kumasi,"Kumasi",Cultural;
    Lahore,"Lahore",Militaristic;
    LaVenta,"La Venta",Religious;
    MexicoCity,"Mexico City",Industrial;
    Mitla,"Mitla",Scientific;
    Mogadishu,"Mogadishu",Trade;
    MohenjoDaro,"Mohenjo-Daro",Cultural;
    Muscat,"Muscat",Trade;
    Nalanda,"Nalanda",Scientific;
    NanMadol,"Nan Madol",Cultural;
    Nazca,"Nazca",Religious;
    Ngazargamu,"Ngazargamu",Militaristic;
    Preslav,"Preslav",Militaristic;
    RapaNui,"Rapa Nui",Cultural;
    Samarkand,"Samarkand",Trade;
    Singapore,"Singapore",Industrial;
    Taruga,"Taruga",Scientific;
    Valletta,"Valletta",Militaristic;
    VaticanCity,"Vatican City",Religious;
    Venice,"Venice",Trade;
    Vilnius,"Vilnius",Cultural;
    Wolin,"Wolin",Militaristic;
    Yerevan,"Yerevan",Religious;
    Zanzibar,"Zanzibar",Trade;
}

impl CityState {
    /// Civilization collection order after XP2 deletions. Vikings declares
    /// reverse references to both expansions. Maya references XP2 and
    /// Babylon references Maya.
    pub const DRAW_ORDER: [Self; 48] = {
        use CityState::*;
        [
            Brussels,
            BuenosAires,
            Geneva,
            Hattusa,
            HongKong,
            BandarBrunei,
            Jerusalem,
            Kabul,
            Kandy,
            Kumasi,
            LaVenta,
            Mogadishu,
            MohenjoDaro,
            NanMadol,
            Preslav,
            Valletta,
            Vilnius,
            Yerevan,
            Zanzibar,
            Auckland,
            Antananarivo,
            Armagh,
            Granada,
            Muscat,
            Mitla,
            Venice,
            Anshan,
            Akkad,
            Bologna,
            Cahokia,
            Cardiff,
            Fez,
            MexicoCity,
            Nazca,
            Ngazargamu,
            RapaNui,
            Caguana,
            Hunza,
            Lahore,
            Singapore,
            Taruga,
            VaticanCity,
            Ayutthaya,
            Chinguetti,
            Johannesburg,
            Nalanda,
            Samarkand,
            Wolin,
        ]
    };
}

#[derive(Clone, Copy, Debug)]
pub struct CityStatePool {
    pub vikings: bool,
    pub maya_gran_colombia: bool,
    pub babylon: bool,
}

impl Default for CityStatePool {
    fn default() -> Self {
        Self {
            vikings: true,
            maya_gran_colombia: true,
            babylon: true,
        }
    }
}

impl CityStatePool {
    pub const EXPANSIONS: Self = Self {
        vikings: false,
        maya_gran_colombia: false,
        babylon: false,
    };

    pub fn identities(self) -> impl Iterator<Item = CityState> {
        use CityState::*;
        CityState::DRAW_ORDER
            .into_iter()
            .filter(move |city| match city {
                Auckland | Antananarivo | Armagh | Granada | Muscat | Mitla => self.vikings,
                Caguana | Hunza | Lahore | Singapore | Taruga | VaticanCity => {
                    self.maya_gran_colombia
                }
                Ayutthaya | Chinguetti | Johannesburg | Nalanda | Samarkand | Wolin => self.babylon,
                _ => true,
            })
    }
}
