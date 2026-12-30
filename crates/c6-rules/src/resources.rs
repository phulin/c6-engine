//! Stock natural resource distribution and placement requirements.
//! ResourceGenerator iterates native database order, independent of
//! the public ResourceKind indices retained in saved games.
use crate::{Feature, HarvestDef, ResourceClass, ResourceDef, Ruleset, Terrain};
use c6_core::CivicKind;
use c6_core::TechKind;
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

pub(crate) fn install(r: &mut Ruleset) {
    let rig = c6_core::ImprovementKind::OffshoreOilRig;
    r.resources[ResourceKind::Oil.index()].water_improvement = Some(rig);
    let boats = ImprovementKind::FishingBoats;
    let celestial = TechKind::CelestialNavigation;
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
        ("bananas",ImprovementKind::Plantation,food,gain(TechKind::Irrigation,20,0)),
        ("crabs",boats,two_gold,gain(celestial,0,40)),
        ("rice",ImprovementKind::Farm,food,gain(TechKind::Pottery,20,0)),
        ("sheep",ImprovementKind::Pasture,food,gain(TechKind::AnimalHusbandry,20,0)),
        ("maize",ImprovementKind::Farm,two_gold,gain(TechKind::Pottery,0,40)),
        ("citrus",ImprovementKind::Plantation,two_food,None),
        ("cocoa",ImprovementKind::Plantation,gold,None),
        ("coffee",ImprovementKind::Plantation,culture,None),
        ("cotton",ImprovementKind::Plantation,gold,None),
        ("dyes",ImprovementKind::Plantation,faith,None),
        ("furs",ImprovementKind::Camp,food_gold,None),
        ("gypsum",ImprovementKind::Quarry,production_gold,None),
        ("incense",ImprovementKind::Plantation,faith,None),
        ("ivory",ImprovementKind::Camp,production_gold,None),
        ("jade",ImprovementKind::Mine,culture,None),
        ("marble",ImprovementKind::Quarry,culture,None),
        ("mercury",ImprovementKind::Mine,science,None),
        ("pearls",boats,faith,None),
        ("salt",ImprovementKind::Mine,food_gold,None),
        ("silver",ImprovementKind::Mine,gold,None),
        ("spices",ImprovementKind::Plantation,two_food,None),
        ("sugar",ImprovementKind::Plantation,two_food,None),
        ("tea",ImprovementKind::Plantation,science,None),
        ("tobacco",ImprovementKind::Plantation,faith,None),
        ("truffles",ImprovementKind::Camp,gold,None),
        ("whales",boats,production_gold,None),
        ("amber",ImprovementKind::Mine,culture,None),
        ("olives",ImprovementKind::Plantation,production_gold,None),
        ("turtles",boats,science,None),
        ("honey",ImprovementKind::Camp,two_food,None),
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
        .filter(|(key, ..)| r.content.maya_gran_colombia || !matches!(*key, "honey" | "maize"))
        .map(|&(key, frequency, sea_frequency, sites)| Distribution {
            kind: r.resources.iter().find(|v| v.key == key).unwrap().kind,
            frequency,
            sea_frequency,
            sites,
            lake_eligible: key != "whales",
            adjacent_to_land: key == "amber",
        })
        .collect();
    bonuses(r, rig);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum YieldRequirement {
    Tech(c6_core::TechKind),
    Civic(c6_core::CivicKind),
}

fn bonuses(r: &mut Ruleset, rig: ImprovementKind) {
    let food = Yields::whole(1, 0, 0, 0, 0, 0);
    let prod = Yields::whole(0, 1, 0, 0, 0, 0);
    let gold = Yields::whole(0, 0, 2, 0, 0, 0);
    for (imp, requirement, yields) in [
        (
            ImprovementKind::Camp,
            YieldRequirement::Civic(CivicKind::Mercantilism),
            Yields::whole(1, 1, 0, 0, 0, 0),
        ),
        (
            ImprovementKind::Camp,
            YieldRequirement::Tech(TechKind::SyntheticMaterials),
            gold,
        ),
        (
            ImprovementKind::FishingBoats,
            YieldRequirement::Tech(TechKind::Cartography),
            gold,
        ),
        (
            ImprovementKind::FishingBoats,
            YieldRequirement::Tech(TechKind::Plastics),
            food,
        ),
        (
            ImprovementKind::FishingBoats,
            YieldRequirement::Civic(CivicKind::Colonialism),
            prod,
        ),
        (
            ImprovementKind::Mine,
            YieldRequirement::Tech(TechKind::Apprenticeship),
            prod,
        ),
        (
            ImprovementKind::Mine,
            YieldRequirement::Tech(TechKind::Industrialization),
            prod,
        ),
        (
            ImprovementKind::Mine,
            YieldRequirement::Tech(TechKind::SmartMaterials),
            prod,
        ),
        (
            ImprovementKind::Pasture,
            YieldRequirement::Tech(TechKind::Stirrups),
            food,
        ),
        (
            ImprovementKind::Pasture,
            YieldRequirement::Tech(TechKind::ReplaceableParts),
            prod,
        ),
        (
            ImprovementKind::Pasture,
            YieldRequirement::Tech(TechKind::Robotics),
            food,
        ),
        (
            ImprovementKind::Plantation,
            YieldRequirement::Tech(TechKind::ScientificTheory),
            food,
        ),
        (
            ImprovementKind::Plantation,
            YieldRequirement::Civic(CivicKind::Globalization),
            gold,
        ),
        (
            ImprovementKind::Plantation,
            YieldRequirement::Civic(CivicKind::Feudalism),
            food,
        ),
        (
            ImprovementKind::Quarry,
            YieldRequirement::Tech(TechKind::Rocketry),
            prod,
        ),
        (
            ImprovementKind::Quarry,
            YieldRequirement::Tech(TechKind::Gunpowder),
            prod,
        ),
        (
            ImprovementKind::Quarry,
            YieldRequirement::Tech(TechKind::PredictiveSystems),
            prod,
        ),
        (
            ImprovementKind::OilWell,
            YieldRequirement::Tech(TechKind::PredictiveSystems),
            prod,
        ),
        (
            rig,
            YieldRequirement::Tech(TechKind::PredictiveSystems),
            prod,
        ),
    ] {
        r.improvements[imp.index()]
            .bonus_yields
            .push((requirement, yields));
    }
}
