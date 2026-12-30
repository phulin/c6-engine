//! Recurring effects compile into flat slices partitioned by target and channel.

use crate::defs::{AttackMode, Domain, Era, Feature, Ruleset, Terrain, UnitClass};
use c6_core::{
    BitMask192, BuildingKind, CivicKind, DistrictKind, GovernmentKind, PolicyKind, PromotionKind,
    TechKind, UnitKind, WonderKind, Yields,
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

#[macro_use]
mod indexed;
pub mod opinion;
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
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChannelUnit {
    Flat,
    Percent,
    Yields,
    Special,
}

// Each row declares the serialized channel, scalar unit and any additional
// (target, operation) combinations. Keep the declaration in save-file order.
macro_rules! channels {
    ($($name:ident $(= $id:literal)? : $unit:ident $([$(($target:pat, $op:pat)),+])?),+ $(,)?) => {
        indexed_enum! {
            #[repr(u8)]
            #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
            pub enum Channel { $($name $(= $id)?),+ }
        }
        impl Channel {
            const fn unit(self) -> ChannelUnit {
                match self { $(Self::$name => ChannelUnit::$unit,)+ }
            }
            fn accepts(self, target: TargetKind, op: &ModifierOp) -> bool {
                use TargetKind::*;
                use ModifierOp::*;
                match op {
                    Add(_) => self.unit() == ChannelUnit::Flat,
                    AddPercent(_) => self.unit() == ChannelUnit::Percent,
                    AddYields(_) | GreatWorks | PerWonder(_) | PerAdjacentFeature(..)
                    | PerAdjacentTerrain(..) | PerAdjacentTerrainPair(..) | PerSuzerainty(_)
                    | PerEnvoy(_) | PerPopulation(_) | PerTerritoryTerrain(..)
                    | PoweredBuildingBonus(_) => self.unit() == ChannelUnit::Yields,
                    Grant(g) => self == Self::Triggered
                        && target == ModifierDef::grant(*g, Predicate::Always).target,
                    SetFlag(f) => self == Self::Abilities && target == f.target(),
                    PerReligion(ReligionMetric::FollowersPer(0), _) | TradeProgressDifference(0) => false,
                    _ => match (self, target, op) {
                        $($($( (Self::$name, $target, $op) => true, )+)?)+
                        _ => false,
                    },
                }
            }
        }
    }
}

channels! {
    YieldFlat = 0: Yields [
        (City, PerForeignRoutePassingThrough(_)
            | PerImprovedResourceType(..)
            | PerMajorTradingPartner(_)
            | PerCityTerrainPair(..)
            | PerSpecialtyDistrict(_)),
        (Player | City, PerReligion(..))
    ],
    YieldPercent = 1: Percent,
    CombatStrength = 2: Flat [
        (Player, HandicapScale { .. })
    ],
    MovementAllowance = 3: Flat,
    UnitProductionPercent = 4: Percent,
    BuildingProductionPercent = 5: Percent,
    DistrictProductionPercent = 6: Percent,
    WonderProductionPercent = 7: Percent,
    PurchaseDiscountPercent = 8: Percent,
    Amenities = 9: Flat [
        (City, PerCompletedDistrict(..) | ResourceDiversity(crate::ResourceClass::Luxury, _)),
        (_, BankruptcyAmenities | ParkAmenities | ImprovementAmenities(..))
    ],
    Housing = 10: Flat [
        (City, PerCompletedDistrict(..))
    ],
    SightRange = 11: Flat,
    MaintenanceDiscount = 12: Flat,
    BuilderCharges = 13: Flat,
    InfluencePerTurn = 14: Flat,
    GrowthPercent = 15: Percent,
    LoyaltyPerTurn = 16: Flat,
    CitizenPressurePercent = 17: Percent,
    EurekaPercent = 18: Percent,
    InspirationPercent = 19: Percent,
    AttackRange = 20: Flat,
    ExtraAttacks = 21: Flat,
    Abilities = 22: Special,
    AirSlots = 23: Flat,
    SpreadCharges = 24: Flat,
    BorderGrowthPercent = 25: Percent,
    HolySiteAdjacency = 26: Flat,
    FaithPurchaseDiscount = 27: Percent,
    PressureRange = 28: Flat,
    PressurePercent = 29: Percent,
    TheologicalStrength = 30: Flat,
    DistrictAdjacencyPercent = 31: Percent [
        (City, PerHighestAllianceLevel(_))
    ],
    HolySiteProductionPercent = 32: Percent,
    SpreadStrength = 33: Percent,
    TradeSent = 34: Yields [
        (City, TradeProgressDifference(_)
            | PerFlatOriginTerrain(..)
            | PerOriginSpecialtyDistrict(_)
            | PerOriginResource(..)
            | PerOriginFollower(_)
            | PerSpecialtyDistrict(_)
            | PerDestinationImprovement(..)
            | PerDestinationResource(..))
    ],
    TradeReceived = 35: Yields [
        (City, PerDestinationImprovement(..)
            | PerDestinationResource(..))
    ],
    GreatPersonPointsPercent = 36: Percent,
    SpyTimePercent = 37: Percent,
    SpyOffense = 38: Flat,
    SpyDefense = 39: Flat,
    WildcardSlots: Flat,
    MilitarySlots: Flat,
    DistrictCapacity: Flat,
    PoweredRegionalProduction: Flat,
    LevyDiscount: Percent,
    GarrisonLoyalty: Flat,
    DistrictAdjacencyFlat: Yields,
    LocalYieldPercent: Yields [
        (City, HandicapYields { .. }
            | PerImprovedResourceType(..)),
        (Player, PerEarnedGreatPerson { .. })
    ],
    GpFavor: Flat,
    ForeignWorkPressure: Flat,
    TradeCapacity: Flat,
    HarvestFaith: Percent,
    Healing: Flat,
    EnemyHealing: Flat,
    NeutralHealing: Flat,
    NavalKillGoldPercent: Percent,
    GreatPersonPointsFlat: Flat,
    EnvoyPressure: Flat,
    ConversionEnvoys: Flat,
    RelicPercent: Percent,
    RelicFaithPercent: Percent,
    EconomicSlots: Flat,
    DiplomaticSlots: Flat,
    Appeal: Flat,
    FavorPerSuzerainty: Flat,
    MomentScore: Flat,
    GreatPersonFlat: Flat [
        (City, GreatPersonPoints(..))
    ],
    LoyaltyFloor: Flat,
    PressureRemoval: Percent,
    ConversionGold: Flat,
    ReligiousTourismPenalty: Percent,
    ProjectProductionPercent: Percent [
        (City, PerTechCompletion(..))
    ],
    SpaceProductionPercent: Percent,
    CityPower: Flat,
    TourismPercent: Percent,
    PillageYieldPercent: Percent,
    PlunderYieldPercent: Percent,
    TradePost: Yields,
    TradeToDestination: Yields,
    TradeToOrigin: Yields,
    TradeYieldPercent: Percent,
    TradeTourismPercent: Percent,
    TourismFlat: Flat [
        (City, PerCoastalWonder(_))
    ],
    TourismPerFeature: Flat,
    ForeignPressurePercent: Percent,
    ConquestPopulationPercent: Percent,
    StockpileCapacity: Flat,
    ResourceExtraction: Flat [
        (City, ResourceDiversity(crate::ResourceClass::Strategic, _))
    ],
    DistrictYieldFlat: Yields,
    DistrictProductionYieldPercent: Percent,
    BuildingYieldPercent: Percent,
    FreeResource: Special [
        (City | Player, ResourceGrant(..))
    ],
    LuxuryImport: Special [
        (Player, ResourceGrant(..))
    ],
    DiplomaticFavor: Flat,
    DiplomaticVoteRefundPercent: Percent,
    UpgradeGoldDiscount: Percent,
    UnitCo2Reduction: Percent,
    UpgradeResourceDiscount: Percent,
    LeviedUpgradeDiscount: Percent,
    WeaponMaintenanceDiscount: Percent,
    ExperiencePercent: Percent [
        (Unit, HandicapScale { .. })
    ],
    ExtraTechBoosts: Flat,
    FirstEnvoyBonus: Flat,
    RivalEnvoyBonus: Flat,
    SameReligionEnvoyBonus: Flat,
    EncampmentSpyDefense: Flat,
    CounterspySciencePerLevel: Flat,
    WorkTourismPercent: Percent,
    TourismReduction: Percent,
    WoundPenaltyDiscount: Percent,
    OuterDefenseStrength: Flat,
    RangedStrikeStrength: Flat,
    UnitPurchaseDiscount: Percent,
    PeaceConcertPercent: Percent,
    WearinessPercent: Percent,
    PlotCostPercent: Percent,
    LoyaltyPerTitle: Flat,
    InquisitionCharges: Flat,
    AlliancePoints: Flat,
    AllianceTradePoints: Flat,
    AllianceWarPoints: Flat,
    DiplomaticVisibility: Flat,
    StrengthPerVisibilityLevel: Flat,
    SpyCapacity: Flat,
    HarvestPercent: Percent,
    TradePressurePercent: Percent,
    AntiAirStrength: Flat,
    EmbarkedMovement: Flat,
    OverseasPopulation: Flat,
    SpyEstablishReduction: Percent,
    ParkTourismPercent: Percent,
    WonderTourismPercent: Percent,
    GoldAdjacencySciencePercent: Percent,
    ScienceAdjacencyProductionPercent: Percent,
    GreatPersonRefundPercent: Percent,
    FaithPatronageDiscount: Percent,
    Triggered: Special,
    RaidGold: Flat,
    PlunderScience: Flat,
    PlunderCulture: Flat,
    ReligiousTourismPercent: Percent,
    FaithAdjacencyFoodPercent: Percent,
    JumpRange: Flat,
    FlankingPercent: Percent,
    JointWarExperienceRange: Flat,
    KillFaithPercent: Percent,
    DistrictChargePercent: Percent,
    WonderChargePercent: Percent,
    WonderEraTechBoosts: Flat,
    WonderEraCivicBoosts: Flat,
    OwnedLuxuryAmenities: Flat,
    OwnedLuxuryAttack: Flat,
    WorkYield: Yields,
    MilitaryToWildcard: Flat,
    MaxWarmongerPercent: Percent,
    MartialLawLoyalty: Flat,
    SupportPercent: Percent,
    AdjacentAntiCavalry: Flat,
    GeneralPointsOnKill: Flat,
    TrainedSciencePercent: Percent,
    ImprovedRouteLevel: Flat,
    FeatureAppeal: Flat,
    FreePowerPercent: Percent,
    GreenEnergyTourismPercent: Percent,
    DeferredSpreadCharges: Flat,
    HealingAura: Flat,
    FormationDiscount: Percent,
    ImprovementTourismPercent: Percent,
    ResortTourismPercent: Percent,
    ProjectChargePercent: Percent,
    PostCombatHeal: Flat,
    SuzerainUnitStrength: Flat,
    FaithOnImprovementPlunder: Flat,
    FaithOnDistrictPlunder: Flat,
    WorshipDiscount: Flat,
    FaithOnBuildingPercent: Percent,
    FaithPerDistrict: Flat,
    InternationalTradeYieldPercent: Percent,
    TradeWaterRange: Flat,
    TradeCapacityOnMeeting: Flat,
    RiverCrossingBuildingProductionPercent: Percent,
    RiverCrossingDistrictProductionPercent: Percent,
    NonWonderProductionPercent: Percent,
    TrainedBuilderCharges: Flat,
    FoundingTiles: Flat,
    GreatPersonActivationTiles: Flat,
    InfluencePercent: Percent,
    FriendlyNavalHealing: Flat,
    TradeRouteBonus: Yields,
    LoyaltyGrowthPercent: Percent,
    ClearTerrainStartMovement: Flat,
    DistrictPlacementGoldPerAppeal: Flat,
    KillGoldPercent: Percent,
    NeighborCombatStrength: Flat,
    TrainedCulturePercent: Percent,
    AllDiplomaticToWildcard: Flat,
    FavorPerWildcard: Flat,
    // Changes city output while training any unit, before queue multipliers.
    CityUnitProductionPercent: Percent,
    // Intrinsic melee and ranged ratings of corps and armies.
    FormationStrength: Flat,
    CultureOnBuildingPercent: Percent,
    CultureOnWonderPercent: Percent,
    EmergencyFavorPercent: Percent,
    TourismPerFavor: Flat,
    PopulationOnTraining: Flat,
    // Local to each matching building, before regional competition.
    BuildingYieldChange: Yields,
    AdjacentSameUnitStrength: Flat,
}

impl Channel {
    pub const fn scalar(self, value: i32) -> ModifierOp {
        match self.unit() {
            ChannelUnit::Percent => ModifierOp::AddPercent(value),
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
    FaithBuilding,
    FaithUnit,
    HolySiteBomb,
    ConvertNewCities,
    ProphetSite,
    DoubleUnitTraining,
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
    CaptureCavalry,
    UpgradeFormationOnConquest,
    ImprovementCultureBombUnowned,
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
            | UpgradeFormationOnConquest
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
            | HolySiteBomb
            | DistrictCultureBombOwned
            | ImprovementCultureBombOwned
            | ImprovementCultureBombUnowned
            | ProtectReligiousTourism => TargetKind::Player,
            FaithBuilding | FaithUnit | ProphetSite | DoubleUnitTraining => TargetKind::City,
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
    PerFlatOriginTerrain(Terrain, Yields),
    TradeProgressDifference(u8),
    PerForeignRoutePassingThrough(Yields),
    /// CityDistricts includes completed districts even while pillaged.
    PerCompletedDistrict(crate::DistrictRole, i32),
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
    pub fn new(target: TargetKind, channel: Channel, predicate: Predicate, op: ModifierOp) -> Self {
        Self {
            target,
            channel,
            predicate,
            op,
        }
    }

    pub fn flag(flag: RuleFlag, predicate: Predicate) -> Self {
        Self {
            target: flag.target(),
            channel: Channel::Abilities,
            predicate,
            op: ModifierOp::SetFlag(flag),
        }
    }

    pub fn grant(grant: Grant, predicate: Predicate) -> Self {
        let target = match grant.hook() {
            ModifierHook::GameStart
            | ModifierHook::GoldenAgeStarted
            | ModifierHook::DedicationSelected
            | ModifierHook::TechCompleted => TargetKind::Player,
            ModifierHook::CityAcquired | ModifierHook::RouteStarted => TargetKind::City,
            ModifierHook::TraderMoved => TargetKind::Plot,
            ModifierHook::NewContinentFounded
            | ModifierHook::DistrictCompleted
            | ModifierHook::CityFounded
            | ModifierHook::CityConquered => TargetKind::City,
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

/// Consecutive entries of a bucket whose sources have the same type, in
/// catalog order. A context without any of the sources skips the whole run.
#[derive(Clone, Debug)]
pub struct SourceRun {
    pub sources: Sources,
    range: std::ops::Range<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sources {
    /// Test each entry.
    Any,
    Belief,
    Policy(BitMask192),
    Government(BitMask192),
    Building(BitMask192),
    District(BitMask192),
    Promotion(BitMask192),
    Unit(BitMask192),
}

impl Sources {
    fn of(source: ModifierSource) -> Self {
        let (group, index): (fn(BitMask192) -> Self, _) = match source {
            ModifierSource::Belief(..) => return Self::Belief,
            ModifierSource::Policy(k) => (Self::Policy, k.index()),
            ModifierSource::Government(k) => (Self::Government, k.index()),
            ModifierSource::Building(k) => (Self::Building, k.index()),
            ModifierSource::District(k) => (Self::District, k.index()),
            ModifierSource::Promotion(k) => (Self::Promotion, k.index()),
            ModifierSource::Unit(k) => (Self::Unit, k.index()),
            _ => return Self::Any,
        };
        // Larger catalogs than a mask can describe are always tested.
        if index >= BitMask192::CAPACITY {
            return Self::Any;
        }
        let mut mask = BitMask192::default();
        mask.insert(index);
        group(mask)
    }

    /// Extend a run by one more source of the same type.
    fn join(&mut self, other: Self) -> bool {
        use Sources::*;
        match (self, other) {
            (Any, Any) | (Belief, Belief) => true,
            (Policy(a), Policy(b))
            | (Government(a), Government(b))
            | (Building(a), Building(b))
            | (District(a), District(b))
            | (Promotion(a), Promotion(b))
            | (Unit(a), Unit(b)) => {
                a.union_with(&b);
                true
            }
            _ => false,
        }
    }
}

/// Shared flag sources that can be ruled out using only the unit kind
/// and learned promotions. Any other source needs full evaluation.
#[derive(Clone, Debug, Default)]
struct FlagSources {
    promotions: c6_core::BitMask192,
    kinds: Option<c6_core::BitSet>,
}
impl FlagSources {
    fn compile(entries: &[CompiledModifier], units: usize) -> Option<Self> {
        let mut flags = Self::default();
        for m in entries {
            match m.source {
                ModifierSource::Promotion(id) => {
                    flags.promotions.insert(id.index());
                }
                ModifierSource::Unit(kind) if kind.index() < units => {
                    flags
                        .kinds
                        .get_or_insert_with(|| c6_core::BitSet::new(units))
                        .insert(kind.index());
                }
                _ => return None,
            }
        }
        Some(flags)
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
    flag_sources: Vec<Option<FlagSources>>,
    /// Shared entries by source type, indexed through `run_offsets`.
    runs: Vec<SourceRun>,
    run_offsets: Vec<u32>,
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
        for b in rules.available_buildings() {
            push(ModifierSource::Building(b.kind), &b.modifiers);
            push(ModifierSource::EmpireBuilding(b.kind), &b.empire_modifiers);
        }
        for d in rules.available_districts() {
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

        let flag_sources = buckets[Self::FLAGS..]
            .iter()
            .map(|entries| FlagSources::compile(entries, rules.units.len()))
            .collect();
        let promotion_sources = buckets[..Self::HOOKS]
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
        if let Some(m) = entries
            .iter()
            .find(|m| !m.def.channel.accepts(m.def.target, &m.def.op))
        {
            return Err((m.source, m.def.channel, m.def.op));
        }
        let mut runs: Vec<SourceRun> = Vec::new();
        let mut run_offsets = vec![0];
        for bucket in offsets[..=Self::HOOKS].windows(2) {
            let first = runs.len();
            for i in bucket[0]..bucket[1] {
                let sources = Sources::of(entries[i as usize].source);
                if let Some(run) = runs[first..].last_mut()
                    && run.sources.join(sources)
                {
                    run.range.end = i + 1;
                } else {
                    runs.push(SourceRun {
                        sources,
                        range: i..i + 1,
                    });
                }
            }
            run_offsets.push(runs.len() as u32);
        }
        Ok(Self {
            entries,
            offsets,
            promotion_sources,
            flag_sources,
            runs,
            run_offsets,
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
        self.may_grant_unit_flag(leader, flag, learned, || None)
    }

    /// The kind is needed only when unit definitions grant this flag.
    /// An unavailable kind leaves this a conservative possibility test.
    #[inline]
    pub fn may_grant_unit_flag(
        &self,
        leader: Option<crate::Leader>,
        flag: RuleFlag,
        learned: &c6_core::BitMask192,
        kind: impl FnOnce() -> Option<UnitKind>,
    ) -> bool {
        let Some(sources) = &self.flag_sources[flag as usize] else {
            return true;
        };
        sources.promotions.intersects(learned)
            || sources
                .kinds
                .as_ref()
                .is_some_and(|kinds| kind().is_none_or(|id| kinds.contains(id.index())))
            || leader.is_some_and(|id| {
                !self
                    .bucket((id as usize + 1) * Self::STRIDE + Self::FLAGS + flag as usize)
                    .is_empty()
            })
    }

    #[inline]
    pub fn may_modify_unit(&self, channel: Channel, learned: &c6_core::BitMask192) -> bool {
        self.promotion_sources[Self::bucket_index(TargetKind::Unit, channel)]
            .as_ref()
            .is_none_or(|mask| mask.intersects(learned))
    }

    /// The runs of `slice(target, channel)`, in order.
    #[inline]
    pub fn runs(&self, target: TargetKind, channel: Channel) -> &[SourceRun] {
        let i = Self::bucket_index(target, channel);
        &self.runs[self.run_offsets[i] as usize..self.run_offsets[i + 1] as usize]
    }

    #[inline]
    pub fn run(&self, run: &SourceRun) -> &[CompiledModifier] {
        &self.entries[run.range.start as usize..run.range.end as usize]
    }

    #[inline]
    pub fn slice(&self, target: TargetKind, channel: Channel) -> &[CompiledModifier] {
        self.bucket(Self::bucket_index(target, channel))
    }
}

mod compiled_rules;
pub use compiled_rules::CompiledRules;

#[cfg(test)]
mod tests;
