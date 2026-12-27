//! The ONE unified declarative modifier system for c6-engine.
//!
//! All recurring effects from policies, buildings, districts, wonders,
//! governments, promotions, and units compile into flat slices partitioned by
//! `(TargetKind, Channel)` so hot queries touch only relevant modifiers.

use crate::defs::{AttackMode, Domain, Era, Feature, Ruleset, Terrain, UnitClass};
use c6_core::{
    BuildingKind, CivicKind, DistrictKind, GovernmentKind, PolicyKind, PromotionKind, TechKind,
    UnitKind, WonderKind, Yields,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModifierSource {
    Global,
    Leader(crate::Leader),
    Civilization(crate::Civilization),
    Policy(PolicyKind),
    Belief(c6_core::BeliefId, crate::BeliefKind),
    Government(GovernmentKind),
    Building(BuildingKind),
    District(DistrictKind),
    Wonder(WonderKind),
    Promotion(PromotionKind),
    Unit(UnitKind),
    /// Applies to recipients throughout the owner’s empire.
    EmpireBuilding(BuildingKind),
}

// Every index used in the packed modifier tables must grow with its enum.
// Keep the public discriminants dense and reject gaps at compile time.
macro_rules! indexed_enum {
    ($(#[$attr:meta])* pub enum $name:ident { $($item:ident $(= $id:literal)?),+ $(,)? }) => {
        $(#[$attr])*
        pub enum $name { $($item $(= $id)?),+ }

        impl $name {
            pub const COUNT: usize = {
                let ids = [$(Self::$item as usize),+];
                let mut i = 0;
                while i < ids.len() {
                    assert!(ids[i] == i);
                    i += 1;
                }
                ids.len()
            };
        }
    };
}

indexed_enum! {
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TargetKind {
    Player = 0,
    City = 1,
    Plot = 2,
    Unit = 3,
    Combat = 4,
}
}

indexed_enum! {
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Channel {
    YieldFlat = 0,
    YieldPercent = 1,
    CombatStrength = 2,
    MovementAllowance = 3,
    UnitProductionPercent = 4,
    BuildingProductionPercent = 5,
    DistrictProductionPercent = 6,
    WonderProductionPercent = 7,
    PurchaseDiscountPercent = 8,
    Amenities = 9,
    Housing = 10,
    SightRange = 11,
    MaintenanceDiscount = 12,
    BuilderCharges = 13,
    InfluencePerTurn = 14,
    GrowthPercent = 15,
    LoyaltyPerTurn = 16,
    CitizenPressurePercent = 17,
    EurekaPercent = 18,
    InspirationPercent = 19,
    AttackRange = 20,
    ExtraAttacks = 21,
    Abilities = 22,
    AirSlots = 23,
    SpreadCharges = 24,
    BorderGrowthPercent = 25,
    HolySiteAdjacency = 26,
    FaithPurchaseDiscount = 27,
    PressureRange = 28,
    PressurePercent = 29,
    TheologicalStrength = 30,
    DistrictAdjacencyPercent = 31,
    HolySiteProductionPercent = 32,
    SpreadStrength = 33,
    TradeSent = 34,
    TradeReceived = 35,
    GreatPersonPointsPercent = 36,
    SpyTimePercent = 37,
    SpyOffense = 38,
    SpyDefense = 39,
    WildcardSlots,
    MilitarySlots,
    DistrictCapacity,
    PoweredRegionalProduction,
    LevyDiscount,
    GarrisonLoyalty,
    DistrictAdjacencyFlat,
    LocalYieldPercent,
    GpFavor,
    ForeignWorkPressure,
    TradeCapacity,
    HarvestFaith,
    Healing,
    EnemyHealing,
    NeutralHealing,
    NavalKillGoldPercent,
    GreatPersonPointsFlat,
    EnvoyPressure,
    ConversionEnvoys,
    RelicPercent,
    RelicFaithPercent,
    EconomicSlots,
    DiplomaticSlots,
    Appeal,
    FavorPerSuzerainty,
    MomentScore,
    GreatPersonFlat,
    LoyaltyFloor,
    PressureRemoval,
    ConversionGold,
    ReligiousTourismPenalty,
    ProjectProductionPercent,
    SpaceProductionPercent,
    CityPower,
    TourismPercent,
    PillageYieldPercent,
    PlunderYieldPercent,
    TradePost,
    TradeToDestination,
    TradeToOrigin,
    TradeYieldPercent,
    TradeTourismPercent,
    TourismFlat,
    TourismPerFeature,
    ForeignPressurePercent,
    ConquestPopulationPercent,
    StockpileCapacity,
    ResourceExtraction,
    DistrictYieldFlat,
    DistrictProductionYieldPercent,
    BuildingYieldPercent,
    FreeResource,
    LuxuryImport,
    DiplomaticFavor,
    DiplomaticVoteRefundPercent,
    UpgradeGoldDiscount,
    UnitCo2Reduction,
    UpgradeResourceDiscount,
    LeviedUpgradeDiscount,
    WeaponMaintenanceDiscount,
    ExperiencePercent,
    ExtraTechBoosts,
    FirstEnvoyBonus,
    RivalEnvoyBonus,
    SameReligionEnvoyBonus,
    EncampmentSpyDefense,
    CounterspySciencePerLevel,
    WorkTourismPercent,
    TourismReduction,
    WoundPenaltyDiscount,
    OuterDefenseStrength,
    RangedStrikeStrength,
    UnitPurchaseDiscount,
    PeaceConcertPercent,
    WearinessPercent,
    PlotCostPercent,
    LoyaltyPerTitle,
    InquisitionCharges,
    AlliancePoints,
    AllianceTradePoints,
    AllianceWarPoints,
    DiplomaticVisibility,
    StrengthPerVisibilityLevel,
    SpyCapacity,
    HarvestPercent,
    TradePressurePercent,
    AntiAirStrength,
    EmbarkedMovement,
    OverseasPopulation,
    SpyEstablishReduction,
    ParkTourismPercent,
    WonderTourismPercent,
    GoldAdjacencySciencePercent,
    ScienceAdjacencyProductionPercent,
    GreatPersonRefundPercent,
    FaithPatronageDiscount,
    Triggered,
    RaidGold,
    PlunderScience,
    PlunderCulture,
    ReligiousTourismPercent,
    FaithAdjacencyFoodPercent,
    JumpRange,
    FlankingPercent,
    JointWarExperienceRange,
    KillFaithPercent,
    DistrictChargePercent,
    OwnedLuxuryAmenities,
    OwnedLuxuryAttack,
    WorkYield,
    MilitaryToWildcard,
    MaxWarmongerPercent,
    MartialLawLoyalty,
    SupportPercent,
    AdjacentAntiCavalry,
    GeneralPointsOnKill,
    TrainedSciencePercent,
    ImprovedRouteLevel,
    FeatureAppeal,
    FreePowerPercent,
    GreenEnergyTourismPercent,
    DeferredSpreadCharges,
    HealingAura,
    FormationDiscount,
    ImprovementTourismPercent,
    ResortTourismPercent,
    ProjectChargePercent,
    PostCombatHeal,
    SuzerainUnitStrength,
    FaithOnImprovementPlunder,
    FaithOnDistrictPlunder,
    WorshipDiscount,
    FaithOnBuildingPercent,
    FaithPerDistrict,
    InternationalTradeYieldPercent,
    TradeWaterRange,
    TradeCapacityOnMeeting,
    RiverCrossingBuildingProductionPercent,
    RiverCrossingDistrictProductionPercent,
    NonWonderProductionPercent,
    TrainedBuilderCharges,
}
}

impl Channel {
    /// The scalar unit belongs to the channel, including percentage discounts.
    pub const fn scalar(self, value: i32) -> ModifierOp {
        use Channel::*;
        match self {
            YieldPercent
            | UnitProductionPercent
            | BuildingProductionPercent
            | RiverCrossingBuildingProductionPercent
            | RiverCrossingDistrictProductionPercent
            | NonWonderProductionPercent
            | DistrictProductionPercent
            | WonderProductionPercent
            | FormationDiscount
            | UnitPurchaseDiscount
            | PeaceConcertPercent
            | NavalKillGoldPercent
            | SupportPercent
            | TrainedSciencePercent
            | FlankingPercent
            | WearinessPercent
            | MaxWarmongerPercent
            | PlotCostPercent
            | PurchaseDiscountPercent
            | GrowthPercent
            | CitizenPressurePercent
            | EurekaPercent
            | InspirationPercent
            | BorderGrowthPercent
            | FaithOnBuildingPercent
            | FaithPurchaseDiscount
            | PressurePercent
            | TradePressurePercent
            | DistrictAdjacencyPercent
            | SpyEstablishReduction
            | ImprovementTourismPercent
            | ResortTourismPercent
            | ParkTourismPercent
            | WonderTourismPercent
            | GoldAdjacencySciencePercent
            | ScienceAdjacencyProductionPercent
            | HolySiteProductionPercent
            | SpreadStrength
            | GreatPersonRefundPercent
            | FaithPatronageDiscount
            | GreatPersonPointsPercent
            | SpyTimePercent
            | LevyDiscount
            | HarvestPercent
            | HarvestFaith
            | RelicPercent
            | RelicFaithPercent
            | PressureRemoval
            | ReligiousTourismPercent
            | FaithAdjacencyFoodPercent
            | ReligiousTourismPenalty
            | ProjectProductionPercent
            | SpaceProductionPercent
            | PillageYieldPercent
            | PlunderYieldPercent
            | InternationalTradeYieldPercent
            | TradeYieldPercent
            | ConquestPopulationPercent
            | ForeignPressurePercent
            | TradeTourismPercent
            | DistrictProductionYieldPercent
            | BuildingYieldPercent
            | DiplomaticVoteRefundPercent
            | UpgradeGoldDiscount
            | UnitCo2Reduction
            | UpgradeResourceDiscount
            | LeviedUpgradeDiscount
            | WeaponMaintenanceDiscount
            | WorkTourismPercent
            | TourismReduction
            | ProjectChargePercent
            | DistrictChargePercent
            | KillFaithPercent
            | WoundPenaltyDiscount
            | ExperiencePercent
            | FreePowerPercent
            | GreenEnergyTourismPercent
            | TourismPercent => ModifierOp::AddPercent(value),
            _ => ModifierOp::Add(value),
        }
    }
}

indexed_enum! {
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RuleFlag {
    IgnoresTerrainCost,
    IgnoresRiverPenalty,
    MoveAfterAttack,
    ScaleCliffs,
    IgnoreHills,
    IgnoreWoods,
    AttackAfterMoving,
    HealAfterAction,
    LandVictorySpread,
    ExertZoneOfControl,
    Concealed,
    SeeThroughFeatures,
    AdvancedPillaging,
    SettlementDisabled,
    AutomaticTheme,
    MissionaryTerrain,
    MonasticIsolation,
    JesuitEducation,
    FaithUnit,
    HolySiteBomb,
    ConvertNewCities,
    ProphetSite,
    DoubleNavalTraining,
    ForeignRecruitmentEureka,
    Martyr,
    PreventResourceHarvest,
    SkipFreeCity,
    BlockRockBands,
    UnlimitedPromotionChoices,
    DisableInfluence,
    NoForeignHealing,
    FreePromotion,
    DisableGrievanceDecay,
    TradePlunderImmunity,
    DistrictCultureBombOwned,
    ImprovementCultureBombOwned,
    GoldenAgeQuests,
    ProtectReligiousTourism,
    ShareAllianceSight,
    ConductCoastalRaid,
    AdvancedCoastalRaid,
    NoSurpriseWar,
    EarlyLiberationWar,
    EarlyTerritorialWar,
    CityStateOpenBorders,
    ExcludeGreatPerson,
    LastProphet,
    DisablePersonPoints,
    IgnoreRangedDistrictPenalty,
    EscortMobility,
    IgnoreShores,
    OceanAccess,
    CultureBombConversion,
    ConvertBarbarians,
    FaithMilitaryUnit,
    FirstDistrictReward,
    NoForeignLandTrade,
    TraderEmbark,
}
}

impl RuleFlag {
    pub const fn target(self) -> TargetKind {
        use RuleFlag::*;
        match self {
            SettlementDisabled
            | FirstDistrictReward
            | NoForeignLandTrade
            | TraderEmbark
            | FaithMilitaryUnit
            | ForeignRecruitmentEureka
            | CultureBombConversion
            | AutomaticTheme
            | ConvertNewCities
            | PreventResourceHarvest
            | SkipFreeCity
            | NoForeignHealing
            | DisableGrievanceDecay
            | BlockRockBands
            | UnlimitedPromotionChoices
            | DisableInfluence
            | NoSurpriseWar
            | EarlyLiberationWar
            | CityStateOpenBorders
            | EarlyTerritorialWar
            | ExcludeGreatPerson
            | LastProphet
            | DisablePersonPoints
            | ShareAllianceSight
            | GoldenAgeQuests
            | DistrictCultureBombOwned
            | ImprovementCultureBombOwned
            | ProtectReligiousTourism => TargetKind::Player,
            JesuitEducation | FaithUnit | HolySiteBomb | ProphetSite | DoubleNavalTraining => {
                TargetKind::City
            }
            _ => TargetKind::Unit,
        }
    }
}

mod events;
pub use events::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReligionMetric {
    Cities,
    ForeignCities,
    FollowersPer(u16),
    District(crate::DistrictRole),
    WonderCities,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModifierOp {
    HandicapScale {
        base: i32,
        origin: crate::Difficulty,
        step: i32,
    },
    HandicapYields {
        origin: crate::Difficulty,
        step: Yields,
    },
    PerEarnedGreatPerson {
        percent: Yields,
        cap: i32,
    },
    PerImprovedResourceType(Option<crate::ResourceClass>, Yields),
    PerHighestAllianceLevel(i32),
    PerTechCompletion(TechKind, i32),
    Grant(Grant),
    Add(i32),
    BankruptcyAmenities,
    ParkAmenities,
    ImprovementAmenities(WonderKind, u32, [c6_core::ImprovementKind; 3]),
    GreatWorks,
    AddYields(Yields),
    PerReligion(ReligionMetric, Yields),
    PerWonder(Yields),
    PerCoastalWonder(i32),
    PerSpecialtyDistrict(Yields),
    PerOriginSpecialtyDistrict(Yields),
    PerOriginFollower(Yields),
    PerOriginResource(crate::ResourceClass, Yields),
    PerMajorTradingPartner(Yields),
    PerAdjacentFeature(Feature, Yields),
    PerAdjacentTerrain(Terrain, Yields),
    PerAdjacentTerrainPair(Terrain, Yields),
    PerSuzerainty(Yields),
    PerEnvoy(Yields),
    PerPopulation(Yields),
    GreatPersonPoints(crate::GreatPersonClass, i32),
    ResourceGrant(c6_core::ResourceKind, i32),
    PerTerritoryTerrain(Terrain, Yields),
    PerDestinationImprovement(c6_core::ImprovementKind, Yields),
    PerDestinationResource(crate::ResourceClass, Yields),
    PoweredBuildingBonus(i32),
    AddPercent(i32),
    SetFlag(RuleFlag),
    ResourceDiversity(crate::ResourceClass, i32),
    PerCityTerrainPair(Terrain, Yields),
}

mod predicate;
pub use predicate::Predicate;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModifierDef {
    pub target: TargetKind,
    pub channel: Channel,
    pub predicate: Predicate,
    pub op: ModifierOp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledModifier {
    pub source: ModifierSource,
    pub def: ModifierDef,
}

impl ModifierDef {
    pub fn flag(flag: RuleFlag, predicate: Predicate) -> Self {
        Self {
            target: flag.target(),
            channel: Channel::Abilities,
            predicate,
            op: ModifierOp::SetFlag(flag),
        }
    }

    fn compatible(&self) -> bool {
        use Channel::*;
        use ModifierOp::*;
        let yields = matches!(
            self.channel,
            YieldFlat
                | WorkYield
                | LocalYieldPercent
                | TradeSent
                | TradeReceived
                | TradePost
                | TradeToDestination
                | TradeToOrigin
                | DistrictYieldFlat
                | DistrictAdjacencyFlat
        );
        match self.op {
            HandicapScale { .. } => matches!(
                (self.target, self.channel),
                (TargetKind::Player, CombatStrength) | (TargetKind::Unit, ExperiencePercent)
            ),
            HandicapYields { .. } => {
                self.target == TargetKind::City && self.channel == LocalYieldPercent
            }
            PerCoastalWonder(_) => self.target == TargetKind::City && self.channel == TourismFlat,
            PerHighestAllianceLevel(_) => {
                self.target == TargetKind::City && self.channel == DistrictAdjacencyPercent
            }
            PerEarnedGreatPerson { .. } => {
                self.target == TargetKind::Player && self.channel == LocalYieldPercent
            }
            ResourceDiversity(class, _) => {
                self.target == TargetKind::City
                    && matches!(
                        (class, self.channel),
                        (crate::ResourceClass::Strategic, ResourceExtraction)
                            | (crate::ResourceClass::Luxury, Amenities)
                    )
            }
            PerImprovedResourceType(..) => {
                self.target == TargetKind::City
                    && matches!(self.channel, LocalYieldPercent | YieldFlat)
            }
            PerTechCompletion(..) => {
                self.target == TargetKind::City && self.channel == ProjectProductionPercent
            }
            GreatPersonPoints(..) => {
                self.target == TargetKind::City && self.channel == GreatPersonFlat
            }
            ResourceGrant(..) => {
                matches!(self.target, TargetKind::City | TargetKind::Player)
                    && self.channel == FreeResource
                    || self.target == TargetKind::Player && self.channel == LuxuryImport
            }
            Grant(g) => {
                self.channel == Triggered && self.target == Self::grant(g, Predicate::Always).target
            }
            SetFlag(f) => self.channel == Abilities && self.target == f.target(),
            Add(n) | AddPercent(n) => {
                !yields
                    && !matches!(
                        self.channel,
                        Triggered | Abilities | FreeResource | LuxuryImport
                    )
                    && self.op == self.channel.scalar(n)
            }
            PerOriginSpecialtyDistrict(_) | PerOriginResource(..) | PerOriginFollower(_) => {
                self.target == TargetKind::City && self.channel == TradeSent
            }
            PerMajorTradingPartner(_) | PerCityTerrainPair(..) => {
                self.target == TargetKind::City && self.channel == YieldFlat
            }
            PerSpecialtyDistrict(_) => {
                self.target == TargetKind::City && matches!(self.channel, YieldFlat | TradeSent)
            }
            PerDestinationImprovement(..) | PerDestinationResource(..) => {
                self.target == TargetKind::City && matches!(self.channel, TradeSent | TradeReceived)
            }
            BankruptcyAmenities | ParkAmenities | ImprovementAmenities(..) => {
                self.channel == Amenities
            }
            PerReligion(metric, _) => {
                self.channel == YieldFlat
                    && matches!(self.target, TargetKind::Player | TargetKind::City)
                    && metric != ReligionMetric::FollowersPer(0)
            }
            _ => yields,
        }
    }

    pub fn grant(grant: Grant, predicate: Predicate) -> Self {
        let target = match grant.hook() {
            ModifierHook::GameStart
            | ModifierHook::DedicationSelected
            | ModifierHook::TechCompleted => TargetKind::Player,
            ModifierHook::CityAcquired | ModifierHook::RouteStarted => TargetKind::City,
            ModifierHook::TraderMoved => TargetKind::Plot,
            ModifierHook::CityFounded | ModifierHook::CityConquered => TargetKind::City,
            ModifierHook::UnitDefeated | ModifierHook::CampCleared => TargetKind::Unit,
        };
        Self {
            target,
            channel: Channel::Triggered,
            predicate,
            op: ModifierOp::Grant(grant),
        }
    }
}

/// Fast path for mixed buckets queried for almost every unit. The compact
/// slice retains catalog order, including effects after the promotion block.
#[derive(Clone, Debug, Default)]
struct MixedBucket {
    base: Vec<CompiledModifier>,
    mask: c6_core::BitMask192,
}

impl MixedBucket {
    fn compile(entries: &[CompiledModifier]) -> Self {
        let mut out = Self::default();
        for m in entries {
            if let ModifierSource::Promotion(id) = m.source {
                out.mask.insert(id.index());
            } else {
                out.base.push(m.clone());
            }
        }
        out
    }
}

/// Modifiers pre-indexed by `(TargetKind, Channel)` for zero-allocation O(1) slice lookups.
#[derive(Clone, Debug)]
pub struct CompiledModifiers {
    // Section zero holds shared sources. Subsequent sections are indexed by
    // leader ID. Empty buckets occupy one offset, with no per-bucket capacity.
    entries: Vec<CompiledModifier>,
    offsets: Vec<u32>,
    /// Fast rejection for channels sourced entirely by promotions. A mixed
    /// channel must still run the standard predicate evaluator.
    promotion_sources: Vec<Option<c6_core::BitMask192>>,
    combat: MixedBucket,
    movement: MixedBucket,
}

impl CompiledModifiers {
    #[inline]
    const fn bucket_index(target: TargetKind, channel: Channel) -> usize {
        (target as usize) * Channel::COUNT + (channel as usize)
    }

    const HOOKS: usize = TargetKind::COUNT * Channel::COUNT;
    const FLAGS: usize = Self::HOOKS + ModifierHook::COUNT;
    const STRIDE: usize = Self::FLAGS + RuleFlag::COUNT;

    fn index(def: &ModifierDef) -> usize {
        match def.op {
            ModifierOp::SetFlag(f) => Self::FLAGS + f as usize,
            ModifierOp::Grant(g) => Self::HOOKS + g.hook() as usize,
            _ => Self::bucket_index(def.target, def.channel),
        }
    }

    pub fn compile(rules: &Ruleset) -> Self {
        Self::try_compile(rules).expect("invalid modifier in ruleset")
    }

    pub fn try_compile(rules: &Ruleset) -> Result<Self, (ModifierSource, Channel, ModifierOp)> {
        let mut buckets = vec![Vec::new(); Self::STRIDE];
        let mut push = |source: ModifierSource, list: &[ModifierDef]| {
            for def in list {
                let idx = Self::index(def);
                buckets[idx].push(CompiledModifier {
                    source,
                    def: def.clone(),
                });
            }
        };

        push(ModifierSource::Global, &rules.global_modifiers);
        for belief in &rules.beliefs {
            push(
                ModifierSource::Belief(belief.id, belief.kind),
                &belief.modifiers,
            );
        }
        for p in &rules.policies {
            push(ModifierSource::Policy(p.kind), &p.modifiers);
        }
        for g in &rules.governments {
            push(ModifierSource::Government(g.kind), &g.modifiers);
        }
        for b in &rules.buildings {
            push(ModifierSource::Building(b.kind), &b.modifiers);
            push(ModifierSource::EmpireBuilding(b.kind), &b.empire_modifiers);
        }
        for d in &rules.districts {
            push(ModifierSource::District(d.kind), &d.modifiers);
        }
        for w in &rules.wonders {
            push(ModifierSource::Wonder(w.kind), &w.modifiers);
        }
        for pr in &rules.promotions {
            push(ModifierSource::Promotion(pr.kind), &pr.modifiers);
        }
        for u in &rules.units {
            push(ModifierSource::Unit(u.kind), &u.modifiers);
        }

        let combat = MixedBucket::compile(
            &buckets[Self::bucket_index(TargetKind::Combat, Channel::CombatStrength)],
        );
        let movement = MixedBucket::compile(
            &buckets[Self::bucket_index(TargetKind::Unit, Channel::MovementAllowance)],
        );
        let promotion_sources = buckets
            .iter()
            .map(|bucket| {
                let mut mask = c6_core::BitMask192::default();
                for m in bucket {
                    let ModifierSource::Promotion(id) = m.source else {
                        return None;
                    };
                    mask.insert(id.index());
                }
                Some(mask)
            })
            .collect();
        buckets.resize_with((crate::Leader::ALL.len() + 1) * Self::STRIDE, Vec::new);
        for leader in &rules.leaders {
            for (source, effects) in [
                (ModifierSource::Leader(leader.leader), &leader.abilities),
                (
                    ModifierSource::Civilization(leader.civilization),
                    &leader.civilization_abilities,
                ),
            ] {
                for def in effects {
                    let idx = (leader.leader as usize + 1) * Self::STRIDE + Self::index(def);
                    buckets[idx].push(CompiledModifier {
                        source,
                        def: def.clone(),
                    });
                }
            }
        }
        let mut entries = Vec::with_capacity(buckets.iter().map(Vec::len).sum());
        let mut offsets = Vec::with_capacity(buckets.len() + 1);
        offsets.push(0);
        for mut bucket in buckets {
            entries.append(&mut bucket);
            offsets.push(u32::try_from(entries.len()).expect("modifier index overflow"));
        }
        if let Some(m) = entries.iter().find(|m| !m.def.compatible()) {
            return Err((m.source, m.def.channel, m.def.op));
        }
        Ok(Self {
            entries,
            offsets,
            promotion_sources,
            combat,
            movement,
        })
    }

    #[inline]
    fn bucket(&self, index: usize) -> &[CompiledModifier] {
        &self.entries[self.offsets[index] as usize..self.offsets[index + 1] as usize]
    }

    #[inline]
    pub fn triggered(
        &self,
        leader: Option<crate::Leader>,
        hook: ModifierHook,
    ) -> impl Iterator<Item = &CompiledModifier> {
        self.indexed(leader, Self::HOOKS + hook as usize)
    }

    #[inline]
    pub fn flags(
        &self,
        leader: Option<crate::Leader>,
        flag: RuleFlag,
    ) -> impl Iterator<Item = &CompiledModifier> {
        self.indexed(leader, Self::FLAGS + flag as usize)
    }

    #[inline]
    fn indexed(
        &self,
        leader: Option<crate::Leader>,
        index: usize,
    ) -> impl Iterator<Item = &CompiledModifier> {
        self.bucket(index).iter().chain(
            leader
                .into_iter()
                .flat_map(move |id| self.bucket((id as usize + 1) * Self::STRIDE + index)),
        )
    }

    #[inline]
    pub fn traits(
        &self,
        leader: Option<crate::Leader>,
        target: TargetKind,
        channel: Channel,
    ) -> &[CompiledModifier] {
        let Some(id) = leader else { return &[] };
        self.bucket((id as usize + 1) * Self::STRIDE + Self::bucket_index(target, channel))
    }

    #[inline]
    pub fn may_grant_flag(
        &self,
        leader: Option<crate::Leader>,
        flag: RuleFlag,
        learned: &c6_core::BitMask192,
    ) -> bool {
        let i = Self::FLAGS + flag as usize;
        self.promotion_sources[i]
            .as_ref()
            .is_none_or(|mask| mask.intersects(learned))
            || leader
                .is_some_and(|id| !self.bucket((id as usize + 1) * Self::STRIDE + i).is_empty())
    }

    #[inline]
    pub fn may_modify_unit(&self, channel: Channel, learned: &c6_core::BitMask192) -> bool {
        self.promotion_sources[Self::bucket_index(TargetKind::Unit, channel)]
            .as_ref()
            .is_none_or(|mask| mask.intersects(learned))
    }

    #[inline]
    pub fn candidates(
        &self,
        target: TargetKind,
        channel: Channel,
        learned: Option<&c6_core::BitMask192>,
    ) -> &[CompiledModifier] {
        let bucket = match (target, channel) {
            (TargetKind::Combat, Channel::CombatStrength) => &self.combat,
            (TargetKind::Unit, Channel::MovementAllowance) => &self.movement,
            _ => return self.slice(target, channel),
        };
        if learned.is_some_and(|mask| bucket.mask.intersects(mask)) {
            self.slice(target, channel)
        } else {
            &bucket.base
        }
    }

    #[inline]
    pub fn slice(&self, target: TargetKind, channel: Channel) -> &[CompiledModifier] {
        self.bucket(Self::bucket_index(target, channel))
    }
}

/// Immutable compiled ruleset shared via `Arc<CompiledRules>` across simulation instances.
#[derive(Clone, Debug)]
pub struct CompiledRules {
    pub rules: Ruleset,
    pub tribe_roster: crate::barbarians::TribeRoster,
    pub barbarian_research: crate::barbarians::ResearchSharing,
    pub modifiers: CompiledModifiers,
    /// Generic production candidates in catalog order. Unique units come from player unlocks.
    pub trainable_units: Vec<UnitKind>,
    /// Travel routes in definition order for the weighted police draw.
    pub spy_routes: Vec<DistrictKind>,
    pub embark_tech: Option<TechKind>,
    pub trader_embark_tech: Option<TechKind>,
    pub embark_speed_techs: c6_core::BitMask128,
    pub ocean_tech: Option<TechKind>,
    pub great_people_units: [Option<UnitKind>; crate::GreatPersonClass::COUNT],
    pub urban_defenses: Option<(TechKind, i16)>,
    pub border_civic: Option<CivicKind>,
    pub flanking_civic: Option<CivicKind>,
}

impl CompiledRules {
    pub fn new(rules: Ruleset) -> Self {
        Self::try_new(rules).expect("invalid modifier in ruleset")
    }

    pub fn try_new(rules: Ruleset) -> Result<Self, (ModifierSource, Channel, ModifierOp)> {
        let modifiers = CompiledModifiers::try_compile(&rules)?;
        let mut embark_speed_techs = c6_core::BitMask128::EMPTY;
        for t in &rules.techs {
            if t.boosts_embarked_movement {
                embark_speed_techs.insert(t.kind.index());
            }
        }
        let embark_tech = rules.techs.iter().find(|t| t.allows_embark).map(|t| t.kind);
        let ocean_tech = rules.techs.iter().find(|t| t.allows_ocean).map(|t| t.kind);
        let flanking_civic = rules
            .civics
            .iter()
            .find(|c| c.unlocks_flanking)
            .map(|c| c.kind);
        let trainable_units = rules
            .units
            .iter()
            .filter(|d| d.trainable() && !d.flags.unique)
            .map(|d| d.kind)
            .collect();
        let mut spy_routes: Vec<_> = rules
            .districts
            .iter()
            .filter(|d| d.spy_travel_turns.is_some_and(|n| n > 0))
            .map(|d| d.kind)
            .collect();
        spy_routes.sort_by_key(|k| {
            use crate::DistrictRole::*;
            let d = rules.district(*k);
            (
                d.replaces.is_some(),
                match d.role {
                    Center => 0,
                    Harbor => 1,
                    Aerodrome => 2,
                    CommercialHub => 3,
                    _ => 4,
                },
            )
        });
        Ok(Self {
            urban_defenses: rules
                .techs
                .iter()
                .find(|t| t.urban_defenses > 0)
                .map(|t| (t.kind, t.urban_defenses)),
            border_civic: rules
                .civics
                .iter()
                .find(|c| c.enforces_borders)
                .map(|c| c.kind),
            great_people_units: crate::GreatPersonClass::ALL.map(|c| c.unit(&rules)),
            spy_routes,
            trainable_units,
            trader_embark_tech: rules
                .units
                .iter()
                .find(|u| u.flags.is_trader)
                .and_then(|u| u.early_embark),
            tribe_roster: crate::barbarians::TribeRoster::compile(&rules),
            barbarian_research: crate::barbarians::ResearchSharing::compile(&rules),
            rules,
            modifiers,
            embark_tech,
            embark_speed_techs,
            ocean_tech,
            flanking_civic,
        })
    }
}

impl std::ops::Deref for CompiledRules {
    type Target = Ruleset;
    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.rules
    }
}

#[cfg(test)]
mod tests;
