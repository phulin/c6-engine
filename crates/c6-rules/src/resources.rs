//! Stock natural resource distribution and placement requirements.
//! ResourceGenerator iterates native database order, independent of
//! the public ResourceKind indices retained in saved games.
use crate::{Feature, HarvestDef, ResourceClass, ResourceDef, Ruleset, Terrain};
use c6_core::{ImprovementKind, ResourceKind, Yields};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Distribution {
    pub kind: ResourceKind,
    pub frequency: u8,
    pub sea_frequency: u8,
    pub lake_eligible: bool,
    pub adjacent_to_land: bool,
    sites: u32,
}
const GRASS: u32 = 1 << Terrain::Grassland as u8;
const PLAINS: u32 = 1 << Terrain::Plains as u8;
const DESERT: u32 = 1 << Terrain::Desert as u8;
const TUNDRA: u32 = 1 << Terrain::Tundra as u8;
const SNOW: u32 = 1 << Terrain::Snow as u8;
const COAST: u32 = 1 << Terrain::Coast as u8;
const WOODS: u32 = 1 << (16 + Feature::Woods as u8);
const JUNGLE: u32 = 1 << (16 + Feature::Rainforest as u8);
const MARSH: u32 = 1 << (16 + Feature::Marsh as u8);
const REEF: u32 = 1 << (16 + Feature::Reef as u8);
const fn flood(terrains: u32) -> u32 {
    terrains << 27
}
const fn hills(terrains: u32) -> u32 {
    terrains << 8
}

impl Distribution {
    pub fn allows(self, terrain: Terrain, is_hills: bool, feature: Feature) -> bool {
        let flat = 1 << terrain as u8;
        let mask = match feature {
            Feature::None | Feature::Lake => {
                if is_hills {
                    hills(flat)
                } else {
                    flat
                }
            }
            Feature::Floodplains => flood(flat),
            Feature::GeothermalFissure => return false,
            _ => 1 << (16 + feature as u8),
        };
        self.sites & mask != 0
    }
}
#[rustfmt::skip]
const ORDER: &[(&str,u8,u8,u32)] = &[
    ("bananas", 4, 0, JUNGLE),
    ("cattle", 6, 0, GRASS),
    ("copper", 4, 0, hills(DESERT | GRASS | PLAINS | SNOW | TUNDRA)),
    ("crabs", 0, 17, COAST),
    ("deer", 4, 0, TUNDRA | hills(TUNDRA) | WOODS),
    ("fish", 0, 23, COAST | REEF),
    ("rice", 6, 0, GRASS | flood(GRASS) | MARSH),
    ("sheep", 4, 0, hills(DESERT | GRASS | PLAINS | TUNDRA)),
    ("stone", 10, 0, GRASS | hills(GRASS)),
    ("wheat", 10, 0, PLAINS | flood(DESERT | PLAINS)),
    ("citrus", 2, 0, GRASS | PLAINS),
    ("cocoa", 2, 0, JUNGLE),
    ("coffee", 2, 0, GRASS | JUNGLE),
    ("cotton", 2, 0, GRASS | PLAINS | flood(DESERT | GRASS | PLAINS)),
    ("diamonds", 2, 0, hills(DESERT | GRASS | PLAINS | TUNDRA) | JUNGLE),
    ("dyes", 2, 0, WOODS | JUNGLE),
    ("furs", 2, 0, TUNDRA | WOODS),
    ("gypsum", 2, 0, PLAINS | hills(DESERT | PLAINS | TUNDRA)),
    ("incense", 2, 0, DESERT | PLAINS),
    ("ivory", 2, 0, DESERT | PLAINS | hills(PLAINS) | WOODS | JUNGLE),
    ("jade", 2, 0, GRASS | PLAINS | TUNDRA),
    ("marble", 2, 0, GRASS | hills(GRASS | PLAINS)),
    ("mercury", 2, 0, PLAINS),
    ("pearls", 0, 1, COAST),
    ("salt", 2, 0, DESERT | PLAINS | TUNDRA),
    ("silk", 2, 0, WOODS),
    ("silver", 2, 0, DESERT | TUNDRA | hills(DESERT | TUNDRA)),
    ("spices", 2, 0, WOODS | JUNGLE),
    ("sugar", 2, 0, flood(DESERT | GRASS | PLAINS) | MARSH),
    ("tea", 2, 0, GRASS | hills(GRASS)),
    ("tobacco", 2, 0, GRASS | PLAINS | WOODS | JUNGLE),
    ("truffles", 2, 0, WOODS | JUNGLE | MARSH),
    ("whales", 0, 1, COAST),
    ("wine", 2, 0, GRASS | PLAINS | WOODS),
    ("aluminum", 7, 0, DESERT | PLAINS | hills(DESERT) | JUNGLE),
    ("coal", 10, 0, hills(GRASS | PLAINS) | WOODS),
    ("horses", 11, 0, GRASS | PLAINS),
    ("iron", 10, 0, hills(DESERT | GRASS | PLAINS | TUNDRA)),
    ("niter", 10, 0, DESERT | GRASS | PLAINS | TUNDRA | flood(GRASS | PLAINS)),
    ("oil", 10, 8, COAST | DESERT | SNOW | TUNDRA | flood(DESERT) | MARSH),
    ("uranium", 5, 0, DESERT | GRASS | PLAINS | SNOW | TUNDRA | hills(DESERT | GRASS | PLAINS | SNOW | TUNDRA) | WOODS | JUNGLE),
    ("amber", 2, 1, COAST | WOODS | JUNGLE),
    ("olives", 2, 0, GRASS),
    ("turtles", 0, 5, REEF),
    ("maize", 6, 0, GRASS | PLAINS | flood(GRASS | PLAINS)),
    ("honey", 2, 0, GRASS | PLAINS),
];

/// The Great Merchant and Zanzibar resources precede the strategic
/// resources in the database. They have no map distribution rows.
pub(crate) fn definition_order(rules: &Ruleset) -> Vec<ResourceKind> {
    let mut keys: Vec<_> = ORDER.iter().map(|row| row.0).collect();
    let index = keys.iter().position(|&key| key == "aluminum").unwrap();
    keys.splice(
        index..index,
        [
            "jeans",
            "perfume",
            "cosmetics",
            "toys",
            "cinnamon",
            "cloves",
        ],
    );
    let mut order: Vec<_> = rules.resources.iter().map(|r| r.kind).collect();
    order.sort_by_cached_key(|k| {
        keys.iter()
            .position(|&name| name == rules.resource(*k).key)
            .unwrap_or(usize::MAX)
    });
    order
}

impl ResourceDef {
    /// Improvement_ValidResources.MustRemoveFeature for the ordinary
    /// resource connector. Amber uses a different row for each domain.
    pub fn requires_feature_removal(&self, terrain: Terrain) -> bool {
        matches!(
            self.key.as_str(),
            "wheat"
                | "maize"
                | "copper"
                | "iron"
                | "jade"
                | "mercury"
                | "salt"
                | "silver"
                | "crabs"
                | "pearls"
                | "whales"
        ) || self.key == "amber" && terrain.is_water()
    }

    /// Oil and Amber have different improvements on land and at sea.
    pub fn improvement_on(&self, terrain: Terrain) -> ImprovementKind {
        if terrain.is_water() {
            self.water_improvement.unwrap_or(self.improvement)
        } else {
            self.improvement
        }
    }
}

pub(crate) fn install(r: &mut Ruleset, ids: crate::StockIds) {
    let rig = r
        .improvements
        .iter()
        .find(|i| i.key == "offshore_oil_rig")
        .unwrap()
        .kind;
    r.resources[ids.oil.index()].water_improvement = Some(rig);
    let boats = ids.fishing_boats;
    let celestial = r
        .techs
        .iter()
        .find(|t| t.key == "celestial_navigation")
        .unwrap()
        .kind;
    let gain = |tech, food, gold| {
        Some(HarvestDef {
            tech,
            yields: Yields::whole(food, 0, gold, 0, 0, 0),
        })
    };
    let food = Yields::whole(1, 0, 0, 0, 0, 0);
    let two_food = Yields::whole(2, 0, 0, 0, 0, 0);
    let two_gold = Yields::whole(0, 0, 2, 0, 0, 0);
    let gold = Yields::whole(0, 0, 3, 0, 0, 0);
    let production_gold = Yields::whole(0, 1, 1, 0, 0, 0);
    let food_gold = Yields::whole(1, 0, 1, 0, 0, 0);
    let culture = Yields::whole(0, 0, 0, 0, 1, 0);
    let science = Yields::whole(0, 0, 0, 1, 0, 0);
    let faith = Yields::whole(0, 0, 0, 0, 0, 1);
    #[rustfmt::skip]
    let extra=[
        ("bananas",ids.plantation,food,gain(ids.irrigation,20,0)),
        ("crabs",boats,two_gold,gain(celestial,0,40)),
        ("rice",ids.farm,food,gain(ids.pottery,20,0)),
        ("sheep",ids.pasture,food,gain(ids.animal_husbandry,20,0)),
        ("maize",ids.farm,two_gold,gain(ids.pottery,0,40)),
        ("citrus",ids.plantation,two_food,None),
        ("cocoa",ids.plantation,gold,None),
        ("coffee",ids.plantation,culture,None),
        ("cotton",ids.plantation,gold,None),
        ("dyes",ids.plantation,faith,None),
        ("furs",ids.camp,food_gold,None),
        ("gypsum",ids.quarry,production_gold,None),
        ("incense",ids.plantation,faith,None),
        ("ivory",ids.camp,production_gold,None),
        ("jade",ids.mine,culture,None),
        ("marble",ids.quarry,culture,None),
        ("mercury",ids.mine,science,None),
        ("pearls",boats,faith,None),
        ("salt",ids.mine,food_gold,None),
        ("silver",ids.mine,gold,None),
        ("spices",ids.plantation,two_food,None),
        ("sugar",ids.plantation,two_food,None),
        ("tea",ids.plantation,science,None),
        ("tobacco",ids.plantation,faith,None),
        ("truffles",ids.camp,gold,None),
        ("whales",boats,production_gold,None),
        ("amber",ids.mine,culture,None),
        ("olives",ids.plantation,production_gold,None),
        ("turtles",boats,science,None),
        ("honey",ids.camp,two_food,None),
    ];
    for (key, improvement, yields, harvest) in extra {
        let kind = ResourceKind::new(r.resources.len() as u16);
        let mut name = key.to_owned();
        name[..1].make_ascii_uppercase();
        r.resources.push(ResourceDef {
            kind,
            key: key.into(),
            name,
            class: if harvest.is_some() {
                ResourceClass::Bonus
            } else {
                ResourceClass::Luxury
            },
            amenities: if harvest.is_some() { 0 } else { 4 },
            water_improvement: (key == "amber").then_some(boats),
            sea_resource: improvement == boats || key == "amber",
            co2_per_resource: 0,
            extraction: 0,
            harvest,
            reveal_civic: None,
            reveal_tech: None,
            improvement,
            yields,
        });
    }
    // Zanzibar supplies imports. These have no map distribution or improvement.
    for (key, name) in [("cinnamon", "Cinnamon"), ("cloves", "Cloves")] {
        let kind = ResourceKind::new(r.resources.len() as u16);
        r.resources.push(ResourceDef {
            kind,
            key: key.into(),
            name: name.into(),
            class: ResourceClass::Luxury,
            amenities: 6,
            water_improvement: None,
            sea_resource: false,
            co2_per_resource: 0,
            extraction: 0,
            harvest: None,
            reveal_civic: None,
            reveal_tech: None,
            improvement: ImprovementKind::NONE,
            yields: Yields::ZERO,
        });
        r.global_modifiers.push(crate::ModifierDef {
            target: crate::TargetKind::Player,
            channel: crate::Channel::LuxuryImport,
            predicate: crate::Predicate::ReceivesCityStateBonus(crate::CityState::Zanzibar),
            op: crate::ModifierOp::ResourceGrant(kind, 1),
        });
    }
    r.distribution = ORDER
        .iter()
        .map(|&(key, frequency, sea_frequency, sites)| Distribution {
            kind: r.resources.iter().find(|v| v.key == key).unwrap().kind,
            frequency,
            sea_frequency,
            sites,
            lake_eligible: key != "whales",
            adjacent_to_land: key == "amber",
        })
        .collect();
    bonuses(r, ids, rig);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum YieldRequirement {
    Tech(c6_core::TechKind),
    Civic(c6_core::CivicKind),
}

fn bonuses(r: &mut Ruleset, ids: crate::StockIds, rig: ImprovementKind) {
    let tech =
        |key: &str| YieldRequirement::Tech(r.techs.iter().find(|t| t.key == key).unwrap().kind);
    let civic =
        |key: &str| YieldRequirement::Civic(r.civics.iter().find(|c| c.key == key).unwrap().kind);
    let food = Yields::whole(1, 0, 0, 0, 0, 0);
    let prod = Yields::whole(0, 1, 0, 0, 0, 0);
    let gold = Yields::whole(0, 0, 2, 0, 0, 0);
    for (imp, requirement, yields) in [
        (
            ids.camp,
            civic("mercantilism"),
            Yields::whole(1, 1, 0, 0, 0, 0),
        ),
        (ids.camp, tech("synthetic_materials"), gold),
        (ids.fishing_boats, tech("cartography"), gold),
        (ids.fishing_boats, tech("plastics"), food),
        (ids.fishing_boats, civic("colonialism"), prod),
        (ids.mine, tech("apprenticeship"), prod),
        (ids.mine, tech("industrialization"), prod),
        (ids.mine, tech("smart_materials"), prod),
        (ids.pasture, tech("stirrups"), food),
        (ids.pasture, tech("replaceable_parts"), prod),
        (ids.pasture, tech("robotics"), food),
        (ids.plantation, tech("scientific_theory"), food),
        (ids.plantation, civic("globalization"), gold),
        (ids.plantation, civic("feudalism"), food),
        (ids.quarry, tech("rocketry"), prod),
        (ids.quarry, tech("gunpowder"), prod),
        (ids.quarry, tech("predictive_systems"), prod),
        (ids.oil_well, tech("predictive_systems"), prod),
        (rig, tech("predictive_systems"), prod),
    ] {
        r.improvements[imp.index()]
            .bonus_yields
            .push((requirement, yields));
    }
}
