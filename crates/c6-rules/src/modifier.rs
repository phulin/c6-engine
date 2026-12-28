//! Recurring effects compile into flat slices partitioned by target and channel.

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

// Reject discriminant gaps at compile time so packed indices grow with each enum.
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
    WonderChargePercent,
    WonderEraTechBoosts,
    WonderEraCivicBoosts,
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
    FoundingTiles,
    GreatPersonActivationTiles,
    InfluencePercent,
    FriendlyNavalHealing,
    TradeRouteBonus,
    LoyaltyGrowthPercent,
    ClearTerrainStartMovement,
    DistrictPlacementGoldPerAppeal,
    KillGoldPercent,
    NeighborCombatStrength,
    TrainedCulturePercent,
    AllDiplomaticToWildcard,
    FavorPerWildcard,
    // Changes city output while training any unit, before queue multipliers.
    CityUnitProductionPercent,
    // Intrinsic melee and ranged ratings of corps and armies.
    FormationStrength,
    CultureOnBuildingPercent,
    CultureOnWonderPercent,
    EmergencyFavorPercent,
    TourismPerFavor,
    PopulationOnTraining,
}
}

impl Channel {
    /// The scalar unit belongs to the channel, including percentage discounts.
    pub const fn scalar(self, value: i32) -> ModifierOp {
        use Channel::*;
        match self {
            YieldPercent
            | UnitProductionPercent
            | CityUnitProductionPercent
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
            | TrainedCulturePercent
            | FlankingPercent
            | WearinessPercent
            | MaxWarmongerPercent
            | PlotCostPercent
            | PurchaseDiscountPercent
            | GrowthPercent
            | LoyaltyGrowthPercent
            | CitizenPressurePercent
            | EurekaPercent
            | InspirationPercent
            | BorderGrowthPercent
            | CultureOnBuildingPercent
            | CultureOnWonderPercent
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
            | EmergencyFavorPercent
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
            | WonderChargePercent
            | KillGoldPercent
            | KillFaithPercent
            | WoundPenaltyDiscount
            | InfluencePercent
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
    FaithBuilding,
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
            FaithBuilding | FaithUnit | ProphetSite | DoubleNavalTraining => TargetKind::City,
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
                | TradeRouteBonus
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
            PerCompletedDistrict(..) => {
                self.target == TargetKind::City && matches!(self.channel, Housing | Amenities)
            }
            PerForeignRoutePassingThrough(_) => {
                self.target == TargetKind::City && self.channel == YieldFlat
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
            TradeProgressDifference(0) => false,
            TradeProgressDifference(_)
            | PerFlatOriginTerrain(..)
            | PerOriginSpecialtyDistrict(_)
            | PerOriginResource(..)
            | PerOriginFollower(_) => self.target == TargetKind::City && self.channel == TradeSent,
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
        if let Some(m) = entries.iter().find(|m| !m.def.compatible()) {
            return Err((m.source, m.def.channel, m.def.op));
        }
        Ok(Self {
            entries,
            offsets,
            promotion_sources,
            flag_sources,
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

mod compiled_rules;
pub use compiled_rules::CompiledRules;

#[cfg(test)]
mod tests;
