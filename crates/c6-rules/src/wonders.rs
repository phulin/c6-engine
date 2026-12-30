//! One-time construction rewards and recurring, ownership-dependent effects.
use crate::{Era, ModifierDef, Ruleset};
use c6_core::{DistrictKind, ImprovementKind};
use c6_core::{UnitKind, Yields as Y};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WonderReward {
    Units(UnitKind, u8),
    Inspiration(Era),
    ProphetOrApostle(UnitKind),
    GoldPercent(i64),
    VictoryPoints(u16),
    GovernorTitles(u8),
    Envoys(u16),
    PromoteArmy,
    AmenitiesFromLakes,
    PopulationAllCities {
        amount: u16,
        inspiration: c6_core::CivicKind,
    },
    EurekasThrough(Era),
    FreeResearch {
        civic: bool,
        count: u8,
    },
    CheapestBuildingOverseas,
    MilitaryUnits(UnitKind, u8),
}

pub(crate) fn populate(r: &mut Ruleset) {
    use crate::{
        Channel::*, DistrictRole as D, Feature as F, GreatPersonClass as G, ModifierOp::*,
        Predicate::*, TargetKind::*, Terrain as T,
    };
    use WonderReward::*;
    for (key, wonder, t) in [
        (
            "guru",
            "meenakshi_temple",
            crate::training::Training::GuruGuidance,
        ),
        (
            "archaeologist",
            "terracotta_army",
            crate::training::Training::ArchaeologistPassage,
        ),
    ] {
        if let Some(w) = r.wonders.iter().find(|d| d.key == wonder)
            && let Some(u) = r.units.iter_mut().find(|d| d.key == key)
        {
            u.wonder_training = Some((w.kind, t));
        }
    }
    let unit = |key: &str| r.units.iter().find(|u| u.key == key).unwrap().kind;
    let effect = ModifierDef::new;
    let player = |channel, v| effect(Player, channel, Always, crate::Channel::scalar(channel, v));
    let pct = |predicate, production, science, culture, faith| {
        effect(
            City,
            LocalYieldPercent,
            predicate,
            AddYields(Y {
                production,
                science,
                culture,
                faith,
                ..Y::ZERO
            }),
        )
    };
    // Raiders also have CLASS_NAVAL_RANGED. Naval civilians have none
    // of the three Arsenal tags or the Lighthouse movement tags.
    use crate::AbilityTags as Tags;
    let naval_combat = || AbilityTags(Tags::ADMIRAL);
    let route = || player(TradeCapacity, 1);
    let enlightenment = r
        .civics
        .iter()
        .find(|c| c.key == "the_enlightenment")
        .unwrap()
        .kind;
    r.global_modifiers.push(effect(
        Player,
        ReligiousTourismPenalty,
        HasCivic(enlightenment),
        AddPercent(50),
    ));
    r.global_modifiers.push(effect(
        Unit,
        TheologicalStrength,
        GuidedReligiousUnit,
        Add(5),
    ));
    for w in &mut r.wonders {
        let here = || InWonderCity(w.kind);
        let gp = |class, v| effect(City, GreatPersonFlat, here(), GreatPersonPoints(class, v));
        let plot = |pred, y| effect(Plot, YieldFlat, All(vec![here(), pred]), AddYields(y));
        w.rewards = match w.key.as_str() {
            "stonehenge" => vec![ProphetOrApostle(UnitKind::Apostle)],
            "angkor_wat" => vec![PopulationAllCities {
                amount: 1,
                inspiration: c6_core::CivicKind::EarlyEmpire,
            }],
            "pyramids" => vec![Units(UnitKind::Builder, 1)],
            "broadway" => vec![Inspiration(Era::Atomic)],
            "colossus" => vec![Units(UnitKind::Trader, 1)],
            "mahabodhi_temple" => vec![Units(UnitKind::Apostle, 2), VictoryPoints(2)],
            "terracotta_army" => vec![PromoteArmy],
            // Building modifiers are evaluated by ModifierId, not XML insertion order.
            "statue_of_zeus" => vec![
                MilitaryUnits(UnitKind::Archer, 3),
                MilitaryUnits(UnitKind::BatteringRam, 1),
                MilitaryUnits(UnitKind::Spearman, 3),
            ],
            "torre_de_belem" => vec![CheapestBuildingOverseas],
            "huey_teocalli" => vec![AmenitiesFromLakes],
            "great_library" => vec![EurekasThrough(Era::Classical)],
            "potala_palace" => vec![VictoryPoints(1)],
            "big_ben" => vec![GoldPercent(50)],
            "bolshoi_theatre" => vec![FreeResearch {
                civic: true,
                count: 2,
            }],
            "oxford_university" => vec![FreeResearch {
                civic: false,
                count: 2,
            }],
            "kilwa_kisiwani" => vec![Envoys(3)],
            "kotoku_in" => vec![Units(unit("warrior_monk"), 4)],
            "casa_de_contratacion" => vec![GovernorTitles(3)],
            "statue_liberty" => vec![VictoryPoints(4)],
            "meenakshi_temple" => vec![Units(unit("guru"), 2)],
            _ => vec![],
        };
        let mods = match w.key.as_str() {
            "meenakshi_temple" => vec![effect(
                City,
                UnitPurchaseDiscount,
                UnitType(unit("guru")),
                AddPercent(30),
            )],
            "angkor_wat" => vec![effect(City, Housing, Always, Add(1))],
            "stonehenge" => vec![crate::ModifierDef::flag(
                crate::RuleFlag::ProphetSite,
                here(),
            )],
            "mont_st_michel" => {
                w.grants_promotion = Some(
                    r.promotions
                        .iter()
                        .find(|p| p.key == "martyr")
                        .unwrap()
                        .kind,
                );
                vec![]
            }
            "cristo_redentor" => vec![
                effect(City, ResortTourismPercent, Always, AddPercent(100)),
                crate::ModifierDef::flag(crate::RuleFlag::ProtectReligiousTourism, Always),
            ],
            "temple_artemis" => {
                // These are ImprovementModifiers. Each intact improvement
                // checks for the building nearby without testing its owner.
                r.global_modifiers.push(effect(
                    City,
                    Amenities,
                    Always,
                    ImprovementAmenities(
                        w.kind,
                        4,
                        [
                            ImprovementKind::Camp,
                            ImprovementKind::Pasture,
                            ImprovementKind::Plantation,
                        ],
                    ),
                ));
                vec![]
            }
            "oracle" => {
                // These are class-specific changes on matching districts.
                // They apply even without a base points row (e.g. Thành).
                let mut bonuses = vec![player(FaithPatronageDiscount, 25)];
                for (district, class) in [
                    (DistrictKind::Encampment, G::General),
                    (DistrictKind::Harbor, G::Admiral),
                    (DistrictKind::IndustrialZone, G::Engineer),
                    (DistrictKind::CommercialHub, G::Merchant),
                    (DistrictKind::HolySite, G::Prophet),
                    (DistrictKind::Campus, G::Scientist),
                    (DistrictKind::TheaterSquare, G::Writer),
                ] {
                    bonuses.push(effect(
                        City,
                        GreatPersonFlat,
                        All(vec![here(), HasDistrict(district)]),
                        GreatPersonPoints(class, 2),
                    ));
                }
                bonuses
            }
            "hanging_gardens" => vec![effect(City, GrowthPercent, Always, AddPercent(15))],
            "great_lighthouse" => vec![
                effect(Unit, MovementAllowance, naval_combat(), Add(1)),
                // GREATLIGHTHOUSE_ADD_EMBARKED_ABILITY_TEXT_ONLY has no
                // ability modifiers. The separate owner effect increases
                // GetBaseMoves for every unit using embarked movement.
                player(EmbarkedMovement, 1),
                gp(G::Admiral, 1),
            ],
            "colossus" => vec![route(), gp(G::Admiral, 1)],
            "etemenanki" => vec![
                plot(Feature(F::Floodplains), Y::whole(0, 1, 0, 1, 0, 0)),
                effect(
                    Plot,
                    YieldFlat,
                    Feature(F::Marsh),
                    AddYields(Y::whole(0, 1, 0, 2, 0, 0)),
                ),
            ],
            "statue_of_zeus" => vec![effect(
                City,
                UnitProductionPercent,
                PromotionClass(crate::UnitClass::AntiCavalry),
                AddPercent(50),
            )],
            "torre_de_belem" => vec![
                gp(G::Admiral, 1),
                effect(
                    City,
                    TradeSent,
                    All(vec![here(), InternationalRoute]),
                    PerDestinationResource(
                        crate::ResourceClass::Luxury,
                        Y::whole(0, 0, 2, 0, 0, 0),
                    ),
                ),
            ],
            "biosphere" => vec![
                effect(
                    City,
                    FeatureAppeal,
                    Any(vec![Feature(F::Marsh), Feature(F::Rainforest)]),
                    Add(1),
                ),
                effect(City, FreePowerPercent, Always, AddPercent(200)),
                effect(City, GreenEnergyTourismPercent, Always, AddPercent(100)),
            ],
            "petra" => vec![plot(
                All(vec![
                    Terrain(T::Desert),
                    Not(Box::new(Feature(F::Floodplains))),
                ]),
                Y::whole(2, 1, 2, 0, 0, 0),
            )],
            "huey_teocalli" => vec![effect(
                Plot,
                YieldFlat,
                Feature(F::Lake),
                AddYields(Y::whole(1, 1, 0, 0, 0, 0)),
            )],
            "jebel_barkal" => vec![
                effect(
                    City,
                    YieldFlat,
                    NearWonder(w.kind, 6),
                    AddYields(Y::whole(0, 0, 0, 0, 0, 4)),
                ),
                // XP2 sets the amount to six despite the modifier name.
                effect(
                    City,
                    FreeResource,
                    here(),
                    ResourceGrant(c6_core::ResourceKind::Iron, 6),
                ),
            ],
            "colosseum" => {
                w.amenities = 0;
                w.yields = Y::ZERO;
                let near = || NearWonder(w.kind, 6);
                vec![
                    effect(City, Amenities, near(), Add(2)),
                    effect(City, LoyaltyPerTurn, near(), Add(2)),
                    effect(
                        City,
                        YieldFlat,
                        near(),
                        AddYields(Y::whole(0, 0, 0, 0, 2, 0)),
                    ),
                ]
            }
            "great_library" => vec![
                gp(G::Scientist, 1),
                gp(G::Writer, 1),
                crate::ModifierDef::flag(
                    crate::RuleFlag::ForeignRecruitmentEureka,
                    GpClass(G::Scientist),
                ),
            ],
            "terracotta_army" => vec![gp(G::General, 1)],
            "hagia_sophia" => vec![effect(
                Player,
                SpreadCharges,
                Any(vec![
                    UnitType(UnitKind::Missionary),
                    UnitType(UnitKind::Apostle),
                    UnitType(unit("inquisitor")),
                ]),
                Add(1),
            )],
            "alhambra" => vec![player(MilitarySlots, 1), gp(G::General, 2)],
            "halicarnassus_mausoleum" => vec![plot(
                All(vec![Terrain(T::Coast), Not(Box::new(Feature(F::Lake)))]),
                Y::whole(0, 0, 0, 1, 1, 1),
            )],
            "chichen_itza" => vec![plot(Feature(F::Rainforest), Y::whole(0, 1, 0, 0, 2, 0))],
            "venetian_arsenal" => vec![
                crate::ModifierDef::flag(
                    crate::RuleFlag::DoubleUnitTraining,
                    AbilityTags(
                        Tags::NAVAL_MELEE
                            .or(Tags::NAVAL_RANGED)
                            .or(Tags::NAVAL_CARRIER),
                    ),
                ),
                gp(G::Engineer, 2),
            ],
            "great_zimbabwe" => vec![
                route(),
                gp(G::Merchant, 2),
                effect(
                    City,
                    TradeSent,
                    here(),
                    PerOriginResource(crate::ResourceClass::Bonus, Y::whole(0, 0, 2, 0, 0, 0)),
                ),
            ],
            "forbidden_city" => vec![player(WildcardSlots, 1)],
            "potala_palace" => vec![player(DiplomaticSlots, 1)],
            "ruhr_valley" => vec![
                pct(here(), 20, 0, 0, 0),
                plot(
                    Any(vec![
                        Improvement(ImprovementKind::Mine),
                        Improvement(ImprovementKind::Quarry),
                    ]),
                    Y::whole(0, 1, 0, 0, 0, 0),
                ),
            ],
            "bolshoi_theatre" => vec![gp(G::Writer, 2), gp(G::Musician, 2)],
            "oxford_university" => vec![gp(G::Scientist, 3), pct(here(), 0, 20, 0, 0)],
            "big_ben" => vec![player(EconomicSlots, 1), gp(G::Merchant, 3)],
            "hermitage" => vec![gp(G::Artist, 3)],
            "eiffel_tower" => vec![effect(Plot, Appeal, Always, Add(2))],
            "broadway" => vec![
                gp(G::Writer, 3),
                gp(G::Musician, 3),
                pct(here(), 0, 0, 20, 0),
            ],
            "estadio_do_maracana" => {
                w.amenities = 0;
                w.yields = Y::ZERO;
                vec![
                    effect(City, Amenities, Always, Add(2)),
                    effect(
                        City,
                        YieldFlat,
                        Always,
                        AddYields(Y::whole(0, 0, 0, 0, 6, 0)),
                    ),
                ]
            }
            "sydney_opera_house" => vec![gp(G::Musician, 5)],
            "kotoku_in" => vec![pct(here(), 0, 0, 0, 20)],
            "casa_de_contratacion" => vec![
                gp(G::Merchant, 3),
                effect(
                    City,
                    LocalYieldPercent,
                    All(vec![ForeignContinentCity, EstablishedTitles(1)]),
                    AddYields(Y {
                        production: 15,
                        gold: 15,
                        faith: 15,
                        ..Y::ZERO
                    }),
                ),
            ],
            "st_basils_cathedral" => vec![
                plot(Terrain(T::Tundra), Y::whole(1, 1, 0, 0, 1, 0)),
                effect(City, ReligiousTourismPercent, here(), AddPercent(100)),
            ],
            "taj_mahal" => vec![player(MomentScore, 1)],
            "statue_liberty" => vec![effect(City, LoyaltyFloor, NearWonder(w.kind, 6), Add(100))],
            "amundsen_scott_research_station" => {
                vec![
                    gp(G::Scientist, 5),
                    pct(Always, 10, 20, 0, 0),
                    pct(CityTerrainCount(T::Snow, 5), 10, 20, 0, 0),
                ]
            }
            "machu_picchu" => vec![
                effect(
                    City,
                    DistrictAdjacencyFlat,
                    DistrictRole(D::CommercialHub),
                    PerAdjacentTerrain(T::Mountain, Y::whole(0, 0, 1, 0, 0, 0)),
                ),
                effect(
                    City,
                    DistrictAdjacencyFlat,
                    DistrictRole(D::IndustrialZone),
                    PerAdjacentTerrain(T::Mountain, Y::whole(0, 1, 0, 0, 0, 0)),
                ),
                effect(
                    City,
                    DistrictAdjacencyFlat,
                    DistrictRole(D::TheaterSquare),
                    PerAdjacentTerrain(T::Mountain, Y::whole(0, 0, 0, 0, 1, 0)),
                ),
            ],
            "university_sankore" => vec![
                gp(G::Scientist, 2),
                effect(
                    City,
                    TradeReceived,
                    All(vec![here(), InternationalRoute]),
                    AddYields(Y::whole(0, 0, 0, 2, 0, 0)),
                ),
                effect(
                    City,
                    TradeToOrigin,
                    All(vec![here(), InternationalRoute]),
                    AddYields(Y::whole(0, 0, 1, 1, 0, 0)),
                ),
                effect(
                    City,
                    TradeToOrigin,
                    All(vec![here(), Not(Box::new(InternationalRoute))]),
                    AddYields(Y::whole(0, 0, 0, 2, 0, 1)),
                ),
            ],
            "orszaghaz" => vec![player(FavorPerSuzerainty, 1)],
            "golden_gate_bridge" => vec![
                effect(Plot, Appeal, here(), Add(4)),
                effect(City, ParkTourismPercent, here(), AddPercent(100)),
                effect(City, ImprovementTourismPercent, here(), AddPercent(100)),
            ],
            _ => vec![],
        };
        w.modifiers.extend(mods);
    }
}
