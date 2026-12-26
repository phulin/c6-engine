//! XP2 and installed DLC natural features. Feature selection
//! uses collection order. Board identity keeps its original five indices.
use crate::{Feature, Terrain, disasters::Source};
use c6_core::{NaturalWonderKind, Yields};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Footprint {
    Single,
    Pair,
    Triangle,
    Parallelogram,
    EastPair,
    Dover,
    Fjord,
    Elbow,
    Line,
    Causeway,
    Paititi,
}
impl Footprint {
    pub const fn tiles(self) -> usize {
        use Footprint::*;
        match self {
            Single => 1,
            Pair | EastPair | Dover | Causeway => 2,
            Triangle | Fjord | Line | Paititi => 3,
            Parallelogram | Elbow => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoastRule {
    Inland,
    Coastal,
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WonderTerrain(pub u32);
impl WonderTerrain {
    pub const fn bit(terrain: Terrain, hills: bool, mountain: bool) -> u32 {
        1 << (terrain as u8
            + if mountain {
                16
            } else if hills {
                8
            } else {
                0
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Landmark {
    pub order: u8,
    pub adjacent_training: Option<crate::training::Training>,
    pub entry_training: Option<crate::training::Training>,
    pub teleport: bool,
    pub danger: u8,
    pub international_gold: u8,
    pub adjacent_terrain: WonderTerrain,
    pub healing: u8,
    pub era_yields: Option<(crate::Era, Yields)>,
    pub person_points: Option<[(crate::GreatPersonClass, u8); 2]>,
    pub construction_percent: u8,
    pub thermal_pools: bool,
    pub barrier_reef: bool,
    pub shape: Footprint,
    pub valid: WonderTerrain,
    pub coast: CoastRule,
    pub no_river: bool,
    pub adjacent_land: bool,
    pub adjacent_feature: Option<Feature>,
    pub excluded: WonderTerrain,
    pub clear_neighbors: bool,
    pub avoid_ice: bool,
    pub land_distance: Option<(u8, u8)>,
    pub lake: bool,
    pub fresh: bool,
    pub impassable: bool,
    pub defense: i8,
    pub appeal: i8,
    pub surcharge: u8,
    pub sight: u8,
    pub double_terrain: bool,
    #[serde(default)]
    pub no_resource: bool,
    pub yields: Yields,
    pub adjacent: Yields,
    pub eruption: Option<Source>,
}
use CoastRule::*;
use Footprint::*;
const G: u32 = 1 << Terrain::Grassland as u8;
const P: u32 = 1 << Terrain::Plains as u8;
const T: u32 = 1 << Terrain::Tundra as u8;
const D: u32 = 1 << Terrain::Desert as u8;
const S: u32 = 1 << Terrain::Snow as u8;
const C: u32 = 1 << Terrain::Coast as u8;
const ALL: u32 = G | P | T | D | S;
const M: u32 = ALL << 16;
const fn hills(base: u32) -> u32 {
    base | (base << 8)
}
const fn any(base: u32) -> u32 {
    hills(base) | (base << 16)
}

const fn site(order: u8, shape: Footprint, valid: u32) -> Landmark {
    Landmark {
        order,
        adjacent_training: None,
        entry_training: None,
        teleport: false,
        danger: 0,
        international_gold: 0,
        adjacent_terrain: WonderTerrain(0),
        healing: 0,
        era_yields: None,
        person_points: None,
        construction_percent: 0,
        thermal_pools: false,
        barrier_reef: false,
        shape,
        valid: WonderTerrain(valid),
        coast: Inland,
        no_river: true,
        adjacent_land: false,
        adjacent_feature: None,
        excluded: WonderTerrain(0),
        clear_neighbors: false,
        avoid_ice: false,
        land_distance: None,
        lake: false,
        fresh: false,
        impassable: false,
        defense: 0,
        appeal: 2,
        surcharge: 0,
        sight: 0,
        double_terrain: false,
        no_resource: false,
        yields: Yields::ZERO,
        adjacent: Yields::ZERO,
        eruption: None,
    }
}

// Keep board IDs stable. Before XP1/XP2, the reverse references load
// Indonesia (1F), Vikings (2F) and Australia (E3) in mod ID order.
pub const SITES: [(&str, Landmark); 34] = [
    (
        "Mount Kilimanjaro",
        Landmark {
            impassable: true,
            sight: 2,
            excluded: WonderTerrain(M),
            adjacent: Yields::whole(2, 0, 0, 0, 0, 0),
            eruption: Some(Source::Kilimanjaro),
            ..site(6, Single, M & !(S << 16))
        },
    ),
    (
        "Matterhorn",
        Landmark {
            adjacent_training: Some(crate::training::Training::Alpine),
            impassable: true,
            sight: 2,
            adjacent_land: true,
            adjacent: Yields::whole(0, 0, 0, 0, 1, 0),
            ..site(20, Single, (G | P) << 16)
        },
    ),
    (
        "Mount Vesuvius",
        Landmark {
            impassable: true,
            sight: 2,
            coast: Any,
            adjacent_land: true,
            adjacent: Yields::whole(0, 1, 0, 0, 0, 0),
            eruption: Some(Source::Vesuvius),
            ..site(29, Single, (G | P) << 16)
        },
    ),
    (
        "Mount Everest",
        Landmark {
            adjacent_training: Some(crate::training::Training::Altitude),
            impassable: true,
            sight: 2,
            adjacent_land: true,
            adjacent: Yields::whole(0, 0, 0, 0, 0, 1),
            ..site(4, Triangle, M & !(S << 16))
        },
    ),
    (
        "Tsingy de Bemaraha",
        Landmark {
            impassable: true,
            sight: 1,
            excluded: WonderTerrain(M),
            adjacent: Yields::whole(0, 0, 0, 1, 1, 0),
            ..site(10, Single, hills(G | P | T))
        },
    ),
    (
        "Great Barrier Reef",
        Landmark {
            barrier_reef: true,
            coast: Any,
            avoid_ice: true,
            land_distance: Some((1, 1)),
            yields: Yields::whole(3, 0, 0, 2, 0, 0),
            ..site(0, Pair, C)
        },
    ),
    (
        "Cliffs of Dover",
        Landmark {
            appeal: 4,
            coast: Coastal,
            yields: Yields::whole(2, 0, 3, 0, 3, 0),
            ..site(1, Dover, (P | G) << 8)
        },
    ),
    (
        "Crater Lake",
        Landmark {
            lake: true,
            fresh: true,
            yields: Yields::whole(0, 0, 0, 1, 0, 5),
            ..site(2, Single, P | T)
        },
    ),
    (
        "Dead Sea",
        Landmark {
            healing: 100,
            lake: true,
            clear_neighbors: true,
            excluded: WonderTerrain(M),
            yields: Yields::whole(0, 0, 0, 0, 2, 2),
            ..site(3, Pair, G | D)
        },
    ),
    (
        "Galápagos Islands",
        Landmark {
            impassable: true,
            coast: Any,
            avoid_ice: true,
            land_distance: Some((2, 3)),
            adjacent: Yields::whole(0, 0, 0, 2, 0, 0),
            ..site(5, Pair, C)
        },
    ),
    (
        "Pantanal",
        Landmark {
            defense: -2,
            surcharge: 1,
            excluded: WonderTerrain(S),
            yields: Yields::whole(2, 0, 0, 0, 2, 0),
            ..site(7, Parallelogram, G | P)
        },
    ),
    (
        "Piopiotahi",
        Landmark {
            coast: Any,
            impassable: true,
            sight: 1,
            adjacent: Yields::whole(0, 0, 1, 0, 1, 0),
            ..site(8, Fjord, hills(G | P))
        },
    ),
    (
        "Torres del Paine",
        Landmark {
            impassable: true,
            sight: 2,
            excluded: WonderTerrain(M | D | S),
            double_terrain: true,
            no_resource: true,
            ..site(9, EastPair, hills(G | P | T))
        },
    ),
    (
        "Yosemite",
        Landmark {
            impassable: true,
            sight: 2,
            excluded: WonderTerrain(M),
            adjacent_feature: Some(Feature::Woods),
            adjacent: Yields::whole(1, 0, 1, 1, 0, 0),
            ..site(11, EastPair, P | T)
        },
    ),
    (
        "Delicate Arch",
        Landmark {
            impassable: true,
            sight: 1,
            adjacent: Yields::whole(0, 0, 1, 0, 0, 2),
            ..site(17, Single, hills(D))
        },
    ),
    (
        "Eye of the Sahara",
        Landmark {
            era_yields: Some((crate::Era::Atomic, Yields::whole(0, 1, 0, 3, 0, 0))),
            yields: Yields::whole(0, 2, 0, 1, 0, 0),
            ..site(18, Triangle, hills(D))
        },
    ),
    (
        "Lake Retba",
        Landmark {
            lake: true,
            yields: Yields::whole(0, 1, 2, 0, 2, 0),
            ..site(19, Pair, G | P)
        },
    ),
    (
        "Mount Roraima",
        Landmark {
            impassable: true,
            sight: 2,
            adjacent: Yields::whole(0, 0, 0, 1, 0, 1),
            ..site(21, Elbow, any(G | P))
        },
    ),
    (
        "Ubsunur Hollow",
        Landmark {
            defense: -2,
            surcharge: 1,
            yields: Yields::whole(1, 1, 0, 0, 0, 2),
            ..site(22, Parallelogram, hills(T))
        },
    ),
    (
        "Zhangye Danxia",
        Landmark {
            person_points: Some([
                (crate::GreatPersonClass::General, 2),
                (crate::GreatPersonClass::Merchant, 2),
            ]),
            impassable: true,
            sight: 2,
            ..site(23, Line, M)
        },
    ),
    (
        "Chocolate Hills",
        Landmark {
            defense: 3,
            surcharge: 1,
            sight: 1,
            yields: Yields::whole(1, 2, 0, 1, 0, 0),
            ..site(24, Parallelogram, any(G | P))
        },
    ),
    (
        "Mato Tipila",
        Landmark {
            impassable: true,
            sight: 2,
            adjacent: Yields::whole(0, 1, 0, 0, 0, 1),
            ..site(25, Single, hills(G | P | D | T))
        },
    ),
    (
        "Gobustan",
        Landmark {
            defense: 3,
            surcharge: 1,
            sight: 1,
            yields: Yields::whole(0, 1, 0, 0, 3, 0),
            ..site(26, Triangle, any(P))
        },
    ),
    (
        "Ik-Kil",
        Landmark {
            construction_percent: 50,
            impassable: true,
            fresh: true,
            adjacent_feature: Some(Feature::Rainforest),
            ..site(27, Single, hills(G | P))
        },
    ),
    (
        "Pamukkale",
        Landmark {
            thermal_pools: true,
            impassable: true,
            sight: 1,
            fresh: true,
            ..site(28, Pair, hills(G | P | D))
        },
    ),
    (
        "White Desert",
        Landmark {
            yields: Yields::whole(0, 0, 4, 1, 1, 0),
            ..site(30, Parallelogram, any(D))
        },
    ),
    (
        "Eyjafjallajökull",
        Landmark {
            impassable: true,
            sight: 2,
            adjacent_terrain: WonderTerrain(hills(T | S)),
            adjacent: Yields::whole(1, 0, 0, 0, 1, 0),
            eruption: Some(Source::Eyjafjallajokull),
            ..site(13, EastPair, hills(T | S))
        },
    ),
    (
        "Lysefjord",
        Landmark {
            coast: Any,
            impassable: true,
            sight: 1,
            clear_neighbors: true,
            adjacent_training: Some(crate::training::Training::Lysefjord),
            adjacent: Yields::whole(0, 1, 0, 0, 0, 0),
            ..site(14, Fjord, hills(T | P))
        },
    ),
    (
        "Giant's Causeway",
        Landmark {
            coast: Any,
            impassable: true,
            adjacent_training: Some(crate::training::Training::SpearOfFionn),
            adjacent: Yields::whole(0, 0, 0, 0, 1, 0),
            ..site(15, Causeway, G | P | C)
        },
    ),
    (
        "Uluru",
        Landmark {
            impassable: true,
            sight: 1,
            appeal: 4,
            excluded: WonderTerrain(M | hills(G | P | T | S)),
            adjacent: Yields::whole(0, 0, 0, 0, 2, 2),
            ..site(16, Single, hills(D))
        },
    ),
    (
        "Bermuda Triangle",
        Landmark {
            avoid_ice: true,
            excluded: WonderTerrain(C),
            teleport: true,
            danger: 10,
            entry_training: Some(crate::training::Training::MysteriousCurrents),
            adjacent: Yields::whole(0, 0, 0, 5, 0, 0),
            ..site(31, Triangle, 1 << Terrain::Ocean as u8)
        },
    ),
    (
        "Fountain of Youth",
        Landmark {
            fresh: true,
            entry_training: Some(crate::training::Training::WaterOfLife),
            yields: Yields::whole(0, 0, 0, 4, 0, 4),
            ..site(32, Single, hills(G | P | D))
        },
    ),
    (
        "Paititi",
        Landmark {
            impassable: true,
            international_gold: 4,
            adjacent: Yields::whole(0, 0, 3, 0, 2, 0),
            ..site(33, Paititi, hills(G | P | D))
        },
    ),
    (
        "Hạ Long Bay",
        Landmark {
            no_river: false,
            coast: Any,
            avoid_ice: true,
            land_distance: Some((1, 1)),
            defense: 15,
            yields: Yields::whole(3, 1, 0, 0, 1, 0),
            ..site(12, Pair, C)
        },
    ),
];

pub fn landmark(kind: NaturalWonderKind) -> Option<&'static Landmark> {
    SITES.get(kind.index()).map(|(_, site)| site)
}
