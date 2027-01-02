//! Civilization and leader modifiers and event grants.
use crate::{CombatTrigger, Grant::*, Leader, LeaderDef, PostTrigger, RewardYield, UnitTrigger};
use c6_core::{
    BuildingKind, CivicKind, DistrictKind, ImprovementKind, ResourceKind, TechKind, UnitKind,
};

pub(crate) fn populate(def: &mut LeaderDef) {
    let grants = match def.leader {
        Leader::Victoria => vec![
            ForeignContinentTradeCapacity(1),
            ForeignContinentUnit(crate::UnitClass::Melee),
            DistrictNavalUnit(def.district(DistrictKind::Harbor)),
        ],
        Leader::Sejong => vec![FirstEraTechCulture {
            minimum: crate::Era::Classical,
            science_multiplier: 2,
        }],
        Leader::MansaMusa => vec![GoldenAgeTradeCapacity(1)],
        Leader::Trajan => vec![CheapestBuilding],
        Leader::Kupe => vec![
            StartTech(TechKind::Sailing),
            StartTech(TechKind::Shipbuilding),
            CapitalPopulation(1),
            CapitalUnit(UnitTrigger::CapitalFounded, UnitKind::Builder),
        ],
        Leader::Dido => vec![StartBoost(TechKind::Writing)],
        Leader::Tamar => vec![KillYield {
            yield_kind: RewardYield::Faith,
            percent: 50,
            earlier_era_only: false,
        }],
        Leader::Gorgo => vec![KillYield {
            yield_kind: RewardYield::Culture,
            percent: 50,
            earlier_era_only: false,
        }],
        _ => vec![],
    };
    use crate::{
        Channel::*, Civilization as C, DistrictRole as D, Era, Feature as F, GreatPersonClass as G,
        ModifierDef, ModifierOp::*, Predicate::*, TargetKind::*, Terrain as T, UnitClass as U,
    };
    use c6_core::Yields as Y;
    let effect = ModifierDef::new;
    let player = |channel, n| effect(Player, channel, Always, crate::Channel::scalar(channel, n));
    use crate::AbilityTags as Tags;
    let conventional = Tags::LAND_TRAINING.or(Tags::ADMIRAL).or(Tags::AIRCRAFT);
    let combat = |p, n| effect(Combat, CombatStrength, p, Add(n));
    let city = |channel, p, n| effect(City, channel, p, crate::Channel::scalar(channel, n));
    let plot = |p, y| effect(Plot, YieldFlat, p, AddYields(y));
    let local = |p, production, science, culture| {
        effect(
            City,
            LocalYieldPercent,
            p,
            AddYields(Y {
                production,
                science,
                culture,
                ..Y::ZERO
            }),
        )
    };
    let route = |y| effect(City, TradeSent, InternationalRoute, AddYields(y));
    let adjacent = |role, op| effect(City, DistrictAdjacencyFlat, DistrictRole(role), op);
    let rain = |role, y| adjacent(role, PerAdjacentFeature(F::Rainforest, y));
    let river = |role, y| {
        effect(
            City,
            DistrictAdjacencyFlat,
            All(vec![DistrictRole(role), OnRiver]),
            AddYields(y),
        )
    };
    let culture = Y::whole(0, 0, 0, 0, 1, 0);
    let science = Y::whole(0, 0, 0, 1, 0, 0);
    let faith = Y::whole(0, 0, 0, 0, 0, 1);
    let production = Y::whole(0, 1, 0, 0, 0, 0);
    let gold = Y::whole(0, 0, 1, 0, 0, 0);
    let food = Y::whole(1, 0, 0, 0, 0, 0);
    def.civilization_abilities = match def.civilization {
        C::Maya => vec![plot(Improvement(ImprovementKind::Farm), gold)],
        C::Norway => {
            use crate::AbilityTags as Tags;
            vec![
                ModifierDef::flag(
                    crate::RuleFlag::OceanAccess,
                    HasTech(TechKind::Shipbuilding),
                ),
                ModifierDef::flag(
                    crate::RuleFlag::IgnoreShores,
                    Any(vec![
                        CombatUnit,
                        AbilityTags(Tags::LAND_CIVILIAN.or(Tags::SUPPORT)),
                    ]),
                ),
                effect(
                    Unit,
                    NeutralHealing,
                    AbilityTags(Tags::NAVAL_MELEE),
                    Add(10),
                ),
            ]
        }
        C::Macedon => vec![
            ModifierDef::grant(CaptureEureka, HasDistrict(DistrictKind::Encampment)),
            ModifierDef::grant(CaptureEureka, HasDistrict(DistrictKind::Campus)),
            ModifierDef::grant(CaptureInspiration, HasDistrict(DistrictKind::HolySite)),
            ModifierDef::grant(CaptureInspiration, HasDistrict(DistrictKind::TheaterSquare)),
        ],
        C::Persia => vec![
            player(ImprovedRouteLevel, 1),
            effect(
                Player,
                TradeCapacity,
                HasCivic(CivicKind::PoliticalPhilosophy),
                Add(1),
            ),
            effect(
                City,
                TradeSent,
                Not(Box::new(InternationalRoute)),
                AddYields(Y::whole(0, 0, 2, 0, 1, 0)),
            ),
        ],
        C::Poland => vec![
            player(MilitaryToWildcard, 1),
            ModifierDef::flag(
                crate::RuleFlag::ImprovementCultureBombOwned,
                Improvement(ImprovementKind::Fort),
            ),
            ModifierDef::flag(
                crate::RuleFlag::DistrictCultureBombOwned,
                DistrictRole(D::Encampment),
            ),
        ],
        C::Aztec => vec![player(DistrictChargePercent, 20)],
        C::Australia => {
            let mut abilities = vec![
                city(Housing, CityOnCoast, 3),
                ModifierDef::flag(
                    crate::RuleFlag::ImprovementCultureBombOwned,
                    Improvement(ImprovementKind::Pasture),
                ),
            ];
            for (role, y) in [
                (D::Campus, science),
                (D::CommercialHub, gold),
                (D::HolySite, faith),
                (D::TheaterSquare, culture),
            ] {
                for (threshold, yields) in [(2, y), (4, y + y)] {
                    abilities.push(effect(
                        City,
                        DistrictAdjacencyFlat,
                        All(vec![DistrictRole(role), AppealAtLeast(threshold)]),
                        AddYields(yields),
                    ));
                }
            }
            abilities
        }
        C::Nubia => vec![
            plot(
                All(vec![
                    Improvement(ImprovementKind::Mine),
                    Any(vec![
                        ImprovedResource(crate::ResourceClass::Bonus),
                        ImprovedResource(crate::ResourceClass::Luxury),
                    ]),
                ]),
                gold + gold,
            ),
            plot(
                All(vec![
                    Improvement(ImprovementKind::Mine),
                    ImprovedResource(crate::ResourceClass::Strategic),
                ]),
                production,
            ),
            city(
                UnitProductionPercent,
                TrainingClass {
                    class: U::Ranged,
                    first: Era::Ancient,
                    last: Era::Information,
                },
                30,
            ),
            effect(
                Unit,
                ExperiencePercent,
                AbilityTags(crate::AbilityTags::RANGED),
                AddPercent(50),
            ),
        ],
        C::Vietnam => {
            use crate::Feature::{Marsh, Rainforest, Woods};
            def.specialty_features =
                (1 << Woods as u8) | (1 << Rainforest as u8) | (1 << Marsh as u8);
            def.forest_planting_unlock = Some(CivicKind::MedievalFaires);
            def.building_feature_yields =
                vec![(Woods, culture), (Rainforest, science), (Marsh, production)];
            vec![]
        }
        C::Indonesia => vec![
            adjacent(D::HolySite, PerAdjacentTerrainPair(T::Coast, faith)),
            adjacent(D::Campus, PerAdjacentTerrainPair(T::Coast, science)),
            adjacent(D::TheaterSquare, PerAdjacentTerrainPair(T::Coast, culture)),
            adjacent(
                D::IndustrialZone,
                PerAdjacentTerrainPair(T::Coast, production),
            ),
            city(
                Amenities,
                DistrictNearShallowWater(DistrictKind::EntertainmentComplex),
                1,
            ),
        ],
        C::Khmer => {
            let tourism = |n| {
                city(
                    TourismFlat,
                    All(vec![
                        HasTech(TechKind::Flight),
                        HasBuilding(BuildingKind::Prasat),
                        HasDistrict(DistrictKind::HolySite),
                        PopulationAtLeast(n),
                    ]),
                    10,
                )
            };
            vec![
                city(Amenities, HasDistrict(DistrictKind::Aqueduct), 1),
                effect(
                    City,
                    YieldFlat,
                    HasDistrict(DistrictKind::Aqueduct),
                    PerPopulation(faith),
                ),
                plot(
                    All(vec![
                        Improvement(ImprovementKind::Farm),
                        AdjacentDistrict(DistrictKind::Aqueduct),
                    ]),
                    food + food,
                ),
                plot(
                    All(vec![
                        Improvement(ImprovementKind::Farm),
                        AdjacentDistrict(DistrictKind::HolySite),
                    ]),
                    faith,
                ),
                tourism(10),
                tourism(20),
            ]
        }
        C::Rome => vec![
            ModifierDef::grant(TradingPost(PostTrigger::CityAcquired), Always),
            ModifierDef::grant(CapitalRoad, Always),
            effect(City, TradePost, FriendlyTerritory, AddYields(gold)),
        ],
        C::Mongolia => vec![
            ModifierDef::grant(TradingPost(PostTrigger::RouteStarted), Always),
            effect(Player, DiplomaticVisibility, TradingPostInTarget, Add(1)),
            player(StrengthPerVisibilityLevel, 3),
        ],
        C::Arabia => vec![
            ModifierDef::flag(crate::RuleFlag::LastProphet, Always),
            effect(
                Player,
                YieldFlat,
                Always,
                PerReligion(crate::ReligionMetric::ForeignCities, science),
            ),
        ],
        C::Hungary => vec![
            city(RiverCrossingBuildingProductionPercent, Always, 50),
            city(RiverCrossingDistrictProductionPercent, Always, 50),
        ],
        C::England => vec![
            city(
                BuildingProductionPercent,
                ProducingBuildingIn(D::IndustrialZone),
                20,
            ),
            city(
                UnitProductionPercent,
                UnitType(UnitKind::MilitaryEngineer),
                100,
            ),
            city(BuilderCharges, UnitType(UnitKind::MilitaryEngineer), 2),
            effect(City, YieldFlat, CityPowered, PoweredBuildingBonus(4)),
            city(PoweredRegionalProduction, Always, 4),
            effect(
                Plot,
                ResourceExtraction,
                Any(vec![
                    PlotResource(ResourceKind::Iron),
                    PlotResource(ResourceKind::Coal),
                ]),
                Add(2),
            ),
            city(StockpileCapacity, HasBuilding(BuildingKind::Lighthouse), 10),
            city(StockpileCapacity, HasBuilding(BuildingKind::Shipyard), 10),
            city(StockpileCapacity, HasBuilding(BuildingKind::Seaport), 10),
        ],
        C::Gaul => vec![
            plot(Improvement(ImprovementKind::Mine), culture),
            ModifierDef::flag(
                crate::RuleFlag::ImprovementCultureBombUnowned,
                Improvement(ImprovementKind::Mine),
            ),
        ],
        C::Portugal => vec![
            ModifierDef::flag(crate::RuleFlag::NoForeignLandTrade, Always),
            ModifierDef::flag(
                crate::RuleFlag::TraderEmbark,
                HasCivic(CivicKind::ForeignTrade),
            ),
            player(InternationalTradeYieldPercent, 50),
            player(TradeWaterRange, 15),
            effect(
                City,
                TradeSent,
                Always,
                PerDestinationImprovement(ImprovementKind::Feitoria, Y::whole(0, 1, 4, 0, 0, 0)),
            ),
        ],
        C::Babylon => vec![player(EurekaPercent, 100), local(Always, 0, -50, 0)],
        C::China => vec![
            player(EurekaPercent, 10),
            player(InspirationPercent, 10),
            player(WonderEraTechBoosts, 1),
            player(WonderEraCivicBoosts, 1),
        ],
        C::Russia => vec![
            plot(Terrain(T::Tundra), production + faith),
            player(FoundingTiles, 5),
            city(
                GreatPersonActivationTiles,
                HasDistrict(def.district(DistrictKind::HolySite)),
                1,
            ),
        ],
        C::Germany => vec![city(DistrictCapacity, Always, 1)],
        C::GranColombia => vec![effect(Unit, MovementAllowance, Always, Add(1))],
        C::Ethiopia => [
            crate::ResourceClass::Bonus,
            crate::ResourceClass::Luxury,
            crate::ResourceClass::Strategic,
        ]
        .into_iter()
        .map(|class| {
            effect(
                City,
                TradeSent,
                InternationalRoute,
                PerOriginResource(
                    class,
                    Y {
                        faith: 50,
                        ..Y::ZERO
                    },
                ),
            )
        })
        .chain([
            ModifierDef::flag(
                crate::RuleFlag::FaithUnit,
                UnitType(UnitKind::Archaeologist),
            ),
            ModifierDef::flag(
                crate::RuleFlag::FaithBuilding,
                ProducingBuilding(BuildingKind::MuseumArtifact),
            ),
        ])
        .collect(),
        C::America => vec![
            player(AllDiplomaticToWildcard, 1),
            player(FavorPerWildcard, 1),
        ],
        C::Greece => vec![player(WildcardSlots, 1)],
        C::Egypt => vec![city(RiversideProductionPercent, ProducingNearRiver, 15)],
        C::France => vec![
            city(WonderTourismPercent, Always, 100),
            city(
                WonderProductionPercent,
                WonderEraBetween(Era::Medieval, Era::Industrial),
                20,
            ),
        ],
        C::Brazil => vec![
            city(FeatureAppeal, Feature(F::Rainforest), 2),
            rain(D::Campus, science),
            rain(D::HolySite, faith),
            rain(D::TheaterSquare, culture),
            rain(D::CommercialHub, gold),
        ],
        C::Kongo => vec![effect(
            Player,
            GreatPersonPointsPercent,
            Any(vec![
                GpClass(G::Artist),
                GpClass(G::Musician),
                GpClass(G::Merchant),
            ]),
            AddPercent(50),
        )],
        C::Sumeria => vec![player(LevyDiscount, 50)],
        C::Netherlands => vec![
            city(DistrictProductionPercent, ProducingDistrict(D::Dam), 50),
            city(BuildingProductionPercent, ProducingFloodBarrier, 50),
            ModifierDef::flag(
                crate::RuleFlag::DistrictCultureBombOwned,
                DistrictRole(D::Harbor),
            ),
            river(D::Campus, science + science),
            river(D::IndustrialZone, production + production),
            river(D::TheaterSquare, culture + culture),
        ],
        C::Georgia => {
            let mut rows = Vec::from(ModifierDef::wall_production(50));
            rows.push(ModifierDef::flag(crate::RuleFlag::GoldenAgeQuests, Always));
            rows
        }
        C::Cree => vec![
            effect(
                Player,
                TradeCapacity,
                All(vec![HasTech(TechKind::Pottery), HasCapital]),
                Add(1),
            ),
            ModifierDef::grant(
                CapitalUnit(UnitTrigger::Research(TechKind::Pottery), UnitKind::Trader),
                HasCapital,
            ),
            ModifierDef::grant(
                CapitalUnit(UnitTrigger::CapitalAssigned, UnitKind::Trader),
                HasTech(TechKind::Pottery),
            ),
            ModifierDef::grant(AnnexTradePlot(3), Always),
        ],
        C::Scotland => vec![local(HappyCity, 5, 5, 0), local(EcstaticCity, 5, 5, 0)],
        C::Phoenicia => vec![
            city(LoyaltyFloor, FoundedCoastalHomeContinent, 100),
            effect(Unit, EmbarkedMovement, UnitType(UnitKind::Settler), Add(2)),
            effect(
                Unit,
                SightRange,
                All(vec![UnitType(UnitKind::Settler), Embarked]),
                Add(2),
            ),
            ModifierDef::flag(crate::RuleFlag::IgnoreShores, UnitType(UnitKind::Settler)),
        ],
        C::Zulu => {
            let mut abilities = vec![
                city(GarrisonLoyalty, Always, 3),
                city(
                    GarrisonLoyalty,
                    Any(vec![
                        Formation(crate::MilitaryFormation::Corps),
                        Formation(crate::MilitaryFormation::Army),
                    ]),
                    2,
                ),
                ModifierDef::flag(crate::RuleFlag::UpgradeFormationOnConquest, Always),
            ];
            // The Ikanda trait grants each operating building its own yields.
            // Its district has no separate condition on these changes.
            for building in [
                BuildingKind::Barracks,
                BuildingKind::Stable,
                BuildingKind::Armory,
                BuildingKind::MilitaryAcademy,
            ] {
                abilities.push(effect(
                    City,
                    BuildingYieldChange,
                    HasBuilding(building),
                    AddYields(gold + gold + science),
                ));
            }
            abilities
        }
        C::Inca => vec![plot(Terrain(T::Mountain), production + production)],
        C::Canada => vec![
            player(EmergencyFavorPercent, 100),
            player(TourismPerFavor, 100),
            ModifierDef::flag(crate::RuleFlag::NoSurpriseWar, Always),
            plot(
                All(vec![
                    Any(vec![Terrain(T::Tundra), Terrain(T::Snow)]),
                    Any(vec![
                        Improvement(ImprovementKind::Mine),
                        Improvement(ImprovementKind::LumberMill),
                    ]),
                ]),
                production,
            ),
            plot(
                Any(vec![
                    All(vec![Terrain(T::Tundra), Improvement(ImprovementKind::Mine)]),
                    All(vec![
                        Terrain(T::Snow),
                        Hills,
                        Improvement(ImprovementKind::Mine),
                    ]),
                    All(vec![
                        Terrain(T::Snow),
                        Improvement(ImprovementKind::LumberMill),
                    ]),
                    All(vec![
                        Terrain(T::Tundra),
                        Not(Box::new(Hills)),
                        Improvement(ImprovementKind::LumberMill),
                    ]),
                ]),
                production,
            ),
            plot(
                All(vec![
                    Any(vec![Terrain(T::Tundra), Terrain(T::Snow)]),
                    Any(vec![
                        Improvement(ImprovementKind::Farm),
                        Improvement(ImprovementKind::Camp),
                    ]),
                ]),
                food + food,
            ),
        ],
        C::Maori => vec![
            ModifierDef::flag(crate::RuleFlag::OceanAccess, Always),
            // ABILITY_MANA targets tagged land units. Neither Great
            // Prophets nor Great Engineers carry CLASS_LANDCIVILIAN.
            effect(
                Unit,
                EmbarkedMovement,
                All(vec![
                    UnitDomain(crate::Domain::Land),
                    Not(Box::new(Any(vec![
                        UnitType(UnitKind::GreatProphet),
                        UnitType(UnitKind::GreatEngineer),
                        UnitType(UnitKind::WarriorMonk),
                        UnitType(UnitKind::GiantDeathRobot),
                        UnitType(UnitKind::Spy),
                    ]))),
                ]),
                Add(2),
            ),
            ModifierDef::flag(crate::RuleFlag::ExcludeGreatPerson, GpClass(G::Writer)),
            crate::ModifierDef::flag(crate::RuleFlag::PreventResourceHarvest, Always),
            plot(
                All(vec![
                    HasNotImproved,
                    Any(vec![Feature(F::Woods), Feature(F::Rainforest)]),
                ]),
                production,
            ),
            plot(
                All(vec![
                    HasNotImproved,
                    Any(vec![Feature(F::Woods), Feature(F::Rainforest)]),
                    HasCivic(CivicKind::Mercantilism),
                ]),
                production,
            ),
            plot(
                All(vec![
                    HasNotImproved,
                    Any(vec![Feature(F::Woods), Feature(F::Rainforest)]),
                    HasCivic(CivicKind::Conservation),
                ]),
                production + production,
            ),
            plot(Improvement(ImprovementKind::FishingBoats), food),
            ModifierDef::flag(
                crate::RuleFlag::ImprovementCultureBombOwned,
                Improvement(ImprovementKind::FishingBoats),
            ),
        ],
        C::Mali => vec![
            ModifierDef::flag(
                crate::RuleFlag::FaithBuilding,
                ProducingBuildingIn(D::CommercialHub),
            ),
            // Both flat desert and desert hills feed the City Center's
            // adjacency, including the faith read by Kenzo Tange.
            adjacent(D::Center, PerAdjacentTerrain(T::Desert, food + faith)),
            plot(
                Improvement(ImprovementKind::Mine),
                Y::whole(0, -1, 4, 0, 0, 0),
            ),
            city(CityUnitProductionPercent, Always, -30),
            city(NonWonderProductionPercent, Always, -30),
        ],
        C::Ottomans => vec![
            player(ConquestPopulationPercent, 100),
            city(Amenities, FoundedByAnotherPlayer, 1),
            city(LoyaltyPerTurn, FoundedByAnotherPlayer, 4),
            city(UnitProductionPercent, UnitClass(U::Siege), 50),
            combat(All(vec![UnitClass(U::Siege), CombatVsCityOrDistrict]), 5),
        ],
        C::Spain => vec![
            city(
                LoyaltyPerTurn,
                All(vec![
                    ForeignContinentCity,
                    AdjacentImprovement(ImprovementKind::Mission),
                ]),
                2,
            ),
            effect(
                City,
                TradeSent,
                Always,
                AddYields(Y::whole(0, 1, 3, 0, 0, 2)),
            ),
            city(DistrictProductionPercent, ForeignContinentCity, 25),
            ModifierDef::grant(AcquiredUnit(UnitKind::Builder), ForeignContinentCity),
        ],
        C::Sweden => vec![player(GpFavor, 50)],
        C::India => vec![
            effect(
                Player,
                SpreadCharges,
                UnitType(UnitKind::Missionary),
                Add(2),
            ),
            player(TradePressurePercent, 100),
        ],
        _ => vec![],
    };
    def.abilities = match def.leader {
        // Trajan's free Monument attaches before CopyBuildings replaces
        // the inventory. These effects stack with a transferred Monument.
        Leader::Trajan => vec![
            city(LoyaltyPerTurn, TrajanMonument, 1),
            effect(
                City,
                YieldFlat,
                All(vec![TrajanMonument, CityLoyalty { min: 100, max: 100 }]),
                AddYields(culture),
            ),
        ],
        Leader::Kupe => vec![city(Housing, IsCapital, 3), city(Amenities, IsCapital, 1)],
        Leader::Peter => vec![effect(
            City,
            TradeSent,
            InternationalRoute,
            TradeProgressDifference(3),
        )],
        Leader::MansaMusa => vec![effect(
            City,
            TradeSent,
            InternationalRoute,
            PerFlatOriginTerrain(T::Desert, gold),
        )],
        Leader::Dido => vec![
            city(
                CityDistrictProductionPercent,
                HasDistrict(DistrictKind::Government),
                50,
            ),
            city(TradeCapacity, HasDistrict(DistrictKind::Government), 1),
            city(TradeCapacity, HasGovernmentBuildingTier(1), 1),
            city(TradeCapacity, HasGovernmentBuildingTier(2), 1),
            city(TradeCapacity, HasGovernmentBuildingTier(3), 1),
        ],
        Leader::Saladin => vec![
            player(WorshipDiscount, 90),
            effect(
                City,
                LocalYieldPercent,
                FounderWorshipBuilding,
                AddYields(Y {
                    science: 10,
                    culture: 10,
                    faith: 10,
                    ..Y::ZERO
                }),
            ),
        ],
        Leader::Hammurabi => vec![ModifierDef::flag(
            crate::RuleFlag::FirstDistrictReward,
            Always,
        )],
        Leader::Joao => vec![
            effect(Unit, SightRange, Always, Add(1)),
            ModifierDef::flag(crate::RuleFlag::CityStateOpenBorders, Always),
            player(TradeCapacityOnMeeting, 1),
        ],
        Leader::Tamar => vec![player(SameReligionEnvoyBonus, 1)],
        Leader::Alexander => vec![
            player(WearinessPercent, -100),
            ModifierDef::grant(CaptureHeal(100), HasWorldWonder),
        ],
        Leader::Cyrus => vec![
            city(MartialLawLoyalty, Always, 5),
            effect(Unit, MovementAllowance, RecentSurpriseWar, Add(2)),
            player(MaxWarmongerPercent, 100),
        ],
        Leader::Jadwiga => vec![
            ModifierDef::flag(crate::RuleFlag::CultureBombConversion, Always),
            effect(
                City,
                RelicYield,
                Always,
                AddYields(Y::whole(0, 0, 4, 0, 2, 2)),
            ),
        ],
        Leader::Montezuma => vec![
            player(OwnedLuxuryAmenities, 2),
            effect(Unit, OwnedLuxuryAttack, Always, Add(1)),
        ],
        Leader::JohnCurtin => vec![local(
            Any(vec![RecentWarReceived, RecentCityLiberation]),
            100,
            0,
            0,
        )],
        Leader::Gitarja => vec![
            effect(
                City,
                DistrictYieldFlat,
                All(vec![DistrictRole(D::Center), AdjacentTerrain(T::Coast)]),
                AddYields(faith + faith),
            ),
            // Gitarja grants the ability to CLASS_RELIGIOUS_ALL, but
            // its modifier targets COLLECTION_PLAYER_UNITS.
            ModifierDef::flag(crate::RuleFlag::IgnoreShores, ReligiousShoreGrant),
            ModifierDef::flag(
                crate::RuleFlag::FaithUnit,
                Any(vec![
                    UnitClass(U::NavalMelee),
                    UnitClass(U::NavalRanged),
                    UnitClass(U::NavalRaider),
                    UnitClass(U::NavalCarrier),
                ]),
            ),
        ],
        Leader::Jayavarman => vec![
            ModifierDef::flag(crate::RuleFlag::HolySiteBomb, Always),
            river(D::HolySite, faith + faith),
            city(FaithAdjacencyFoodPercent, DistrictRole(D::HolySite), 100),
            city(Housing, RiverHolySite, 2),
        ],
        Leader::Pedro => vec![player(GreatPersonRefundPercent, 20)],
        Leader::Mvemba => vec![ModifierDef::flag(
            crate::RuleFlag::ExcludeGreatPerson,
            GpClass(G::Prophet),
        )],
        Leader::Gilgamesh => vec![
            player(AllianceWarPoints, 2),
            player(JointWarExperienceRange, 5),
        ],
        Leader::Poundmaker => [ImprovementKind::Camp, ImprovementKind::Pasture]
            .into_iter()
            .flat_map(|improvement| {
                [
                    effect(
                        City,
                        TradeSent,
                        Always,
                        PerDestinationImprovement(improvement, food),
                    ),
                    effect(
                        City,
                        TradeReceived,
                        Always,
                        PerDestinationImprovement(improvement, gold),
                    ),
                ]
            })
            .chain([ModifierDef::flag(
                crate::RuleFlag::ShareAllianceSight,
                Always,
            )])
            .collect(),
        Leader::Pachacuti => vec![effect(
            City,
            TradeSent,
            FriendlyTerritory,
            PerTerritoryTerrain(T::Mountain, food),
        )],
        Leader::QinShiHuang => vec![player(BuilderCharges, 1), player(WonderChargePercent, 15)],
        Leader::KublaiChina | Leader::KublaiMongolia => vec![player(EconomicSlots, 1)],
        Leader::RoughRider => vec![combat(
            All(vec![HomeContinent, AbilityTags(conventional)]),
            5,
        )],
        Leader::TeddyRoosevelt => vec![
            combat(All(vec![HomeContinent, AbilityTags(conventional)]), 5),
            city(Appeal, HasNationalPark, 1),
        ],
        Leader::BullMoose => vec![
            city(Appeal, HasNationalPark, 1),
            plot(
                All(vec![
                    AppealAtLeast(4),
                    Any(vec![AdjacentFeature(F::Woods), AdjacentOwnedWonder]),
                ]),
                Y::whole(0, 0, 0, 0, 2, 0),
            ),
            plot(
                All(vec![
                    AppealAtLeast(4),
                    Any(vec![AdjacentNaturalWonder, AdjacentTerrain(T::Mountain)]),
                ]),
                Y::whole(0, 0, 0, 2, 0, 0),
            ),
        ],
        Leader::Suleiman => vec![city(
            PopulationOnTraining,
            All(vec![
                UnitType(UnitKind::SuleimanJanissary),
                Not(Box::new(FoundedByAnotherPlayer)),
            ]),
            -1,
        )],
        Leader::BasilII => vec![ModifierDef::flag(
            crate::RuleFlag::LandVictorySpread,
            AbilityTags(Tags::BYZANTINE_COMBAT),
        )],
        Leader::Frederick => vec![
            player(MilitarySlots, 1),
            combat(All(vec![OpponentMinor, AbilityTags(conventional)]), 7),
        ],
        // Rulers of the Sahara grants 30% on both, then subtracts
        // 15% on ordinary buildings only.
        Leader::Ramses => vec![
            city(CultureOnBuildingPercent, Always, 15),
            city(CultureOnWonderPercent, Always, 30),
        ],
        Leader::Cleopatra => vec![
            player(AllianceTradePoints, 1),
            route(Y::whole(0, 0, 4, 0, 0, 0)),
            effect(
                City,
                TradeToOrigin,
                InternationalRoute,
                AddYields(food + food),
            ),
            effect(
                City,
                TradeReceived,
                InternationalRoute,
                AddYields(gold + gold),
            ),
        ],
        Leader::Catherine => vec![
            player(DiplomaticVisibility, 1),
            effect(Player, SpyCapacity, HasTech(TechKind::Castles), Add(1)),
            ModifierDef::grant(
                CapitalUnit(UnitTrigger::Research(TechKind::Castles), UnitKind::Spy),
                HasCapital,
            ),
            ModifierDef::grant(
                CapitalUnit(UnitTrigger::CapitalAssigned, UnitKind::Spy),
                HasTech(TechKind::Castles),
            ),
            ModifierDef::flag(crate::RuleFlag::FreePromotion, UnitType(UnitKind::Spy)),
        ],
        Leader::Hojo => vec![
            combat(DivineWind, 5),
            city(
                DistrictProductionPercent,
                Any(vec![
                    ProducingDistrict(D::HolySite),
                    ProducingDistrict(D::TheaterSquare),
                    ProducingDistrict(D::Encampment),
                ]),
                100,
            ),
        ],
        Leader::HaraldVarangian => {
            let mut effects = vec![player(LevyDiscount, 75), player(MaintenanceDiscount, 2)];
            for yield_kind in [
                RewardYield::Faith,
                RewardYield::Science,
                RewardYield::Culture,
            ] {
                effects.push(ModifierDef::grant(
                    KillYield {
                        yield_kind,
                        percent: 50,
                        earlier_era_only: false,
                    },
                    All(vec![Levied, CombatUnit]),
                ));
            }
            effects
        }
        Leader::Harald => vec![
            city(UnitProductionPercent, UnitClass(U::NavalMelee), 50),
            ModifierDef::flag(
                crate::RuleFlag::ConductCoastalRaid,
                UnitClass(U::NavalMelee),
            ),
            effect(
                Player,
                PlunderScience,
                Improvement(ImprovementKind::Mine),
                Add(15),
            ),
            effect(
                Player,
                PlunderCulture,
                Any([
                    ImprovementKind::Quarry,
                    ImprovementKind::Plantation,
                    ImprovementKind::Pasture,
                    ImprovementKind::Camp,
                ]
                .into_iter()
                .map(Improvement)
                .collect()),
                Add(15),
            ),
        ],
        Leader::RobertTheBruce => vec![
            ModifierDef::flag(crate::RuleFlag::EarlyLiberationWar, Always),
            local(RecentLiberationWar, 100, 0, 0),
            effect(Unit, MovementAllowance, RecentLiberationWar, Add(2)),
        ],
        Leader::Chandragupta => vec![
            ModifierDef::flag(crate::RuleFlag::EarlyTerritorialWar, Always),
            combat(RecentTerritorialWar, 5),
            effect(Unit, MovementAllowance, RecentTerritorialWar, Add(2)),
        ],
        Leader::LadySixSky => {
            let yields = |predicate, n| {
                effect(
                    City,
                    LocalYieldPercent,
                    predicate,
                    AddYields(Y {
                        food: n,
                        production: n,
                        gold: n,
                        science: n,
                        culture: n,
                        faith: n,
                    }),
                )
            };
            vec![
                ModifierDef::grant(FoundUnit(UnitKind::Builder), CityCapitalDistance(1, 6)),
                yields(CityCapitalDistance(1, 6), 10),
                yields(CityCapitalDistance(7, 999), -15),
                combat(
                    All(vec![
                        AbilityTags(crate::AbilityTags::MILITARY.or(crate::AbilityTags::ROBOT)),
                        UnitNearCapital(6),
                    ]),
                    5,
                ),
            ]
        }
        Leader::LadyTrieu => {
            use crate::AbilityTags as Tags;
            let eligible = AbilityTags(Tags::GENERAL.or(Tags::SUPPORT).or(Tags::LAND_CIVILIAN));
            let site = |owned| All(vec![eligible.clone(), UnitOnVegetation { owned }]);
            vec![
                combat(site(true), 10),
                combat(site(false), 5),
                effect(Unit, TheologicalStrength, site(true), Add(10)),
                effect(Unit, TheologicalStrength, site(false), Add(5)),
                effect(Unit, MovementAllowance, site(true), Add(2)),
                effect(Unit, MovementAllowance, site(false), Add(1)),
            ]
        }
        Leader::Ambiorix => vec![
            city(TrainedCulturePercent, Always, 20),
            effect(
                Unit,
                NeighborCombatStrength,
                AbilityTags(crate::AbilityTags::BARRACKS),
                Add(2),
            ),
        ],
        // OpponentIsWounded tests the defending unit. A wounded attacker
        // does not give Scythia a defensive bonus (Windows Standard 17478).
        Leader::Tomyris => vec![
            ModifierDef::grant(
                Heal(CombatTrigger::Kill, 30),
                AbilityTags(conventional.or(Tags::RANGED_CAVALRY)),
            ),
            combat(
                All(vec![
                    CombatAttacking,
                    CombatVsWounded,
                    AbilityTags(conventional.or(Tags::RANGED_CAVALRY)),
                ]),
                5,
            ),
            ModifierDef::flag(
                crate::RuleFlag::DoubleUnitTraining,
                Any(vec![
                    PromotionClass(U::LightCavalry),
                    UnitType(UnitKind::ScythianHorseArcher),
                ]),
            ),
        ],
        Leader::Philip => vec![
            effect(
                Player,
                SpreadCharges,
                UnitType(UnitKind::Inquisitor),
                Add(1),
            ),
            effect(
                Unit,
                PressureRemoval,
                UnitType(UnitKind::Inquisitor),
                AddPercent(25),
            ),
            combat(All(vec![DifferentReligion, AbilityTags(conventional)]), 5),
            effect(
                Unit,
                TheologicalStrength,
                All(vec![DifferentReligion, AbilityTags(Tags::RELIGIOUS_ALL)]),
                Add(5),
            ),
        ],
        Leader::Pericles => vec![effect(
            Player,
            LocalYieldPercent,
            Always,
            PerSuzerainty(Y {
                culture: 5,
                ..Y::ZERO
            }),
        )],
        Leader::MenelikII => vec![combat(All(vec![CombatUnit, CombatOnHills]), 4)],
        Leader::Magnificence => vec![plot(FestivalLuxury, culture + culture)],
        Leader::Amanitore => vec![
            city(DistrictProductionPercent, Always, 20),
            city(
                DistrictProductionPercent,
                AdjacentImprovement(ImprovementKind::Pyramid),
                20,
            ),
        ],
        Leader::Wilhelmina => vec![
            route(culture + culture),
            effect(
                City,
                TradeReceived,
                InternationalRoute,
                AddYields(culture + culture),
            ),
        ],

        Leader::Lautaro => vec![combat(
            All(vec![
                AbilityTags(Tags::MILITARY),
                Any(vec![
                    OpponentAge(crate::Age::Golden),
                    OpponentAge(crate::Age::Heroic),
                    OpponentFreeCities,
                ]),
            ]),
            10,
        )],
        Leader::GenghisKhan => {
            let cavalry = Any(vec![
                PromotionClass(U::LightCavalry),
                PromotionClass(U::HeavyCavalry),
                UnitType(UnitKind::MongolianKeshig),
            ]);
            // Capture is attached directly. The strength modifier first grants
            // an ability, so the recipient must also have a matching tag.
            vec![
                combat(All(vec![cavalry.clone(), CavalryAbilityClass]), 3),
                ModifierDef::flag(crate::RuleFlag::CaptureCavalry, cavalry),
            ]
        }
        Leader::Matthias => vec![
            player(LeviedUpgradeDiscount, 75),
            combat(All(vec![Levied, AbilityTags(Tags::MILITARY)]), 5),
            effect(
                Unit,
                MovementAllowance,
                All(vec![Levied, AbilityTags(Tags::MILITARY)]),
                Add(2),
            ),
        ],
        Leader::EleanorEngland | Leader::EleanorFrance => vec![crate::ModifierDef::flag(
            crate::RuleFlag::CourtOfLove,
            Always,
        )],
        Leader::Kristina => vec![crate::ModifierDef::flag(
            crate::RuleFlag::AutomaticTheme,
            Always,
        )],
        Leader::Shaka => vec![effect(
            Unit,
            FormationStrength,
            All(vec![
                UnitDomain(crate::Domain::Land),
                Any(vec![
                    Formation(crate::MilitaryFormation::Corps),
                    Formation(crate::MilitaryFormation::Army),
                ]),
            ]),
            Add(5),
        )],
        _ => vec![],
    };
    def.abilities
        .extend(grants.into_iter().map(|g| ModifierDef::grant(g, Always)));
}
