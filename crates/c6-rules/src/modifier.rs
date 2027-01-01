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
    ($($name:ident : $unit:ident $([$(($target:pat, $op:pat)),+])?),+ $(,)?) => {
        indexed_enum! {
            #[repr(u8)]
            #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
            pub enum Channel { $($name),+ }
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
                    AddYields(_) | PerWonder(_) | PerAdjacentFeature(..)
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
    YieldFlat: Yields [
        (City, PerForeignRoutePassingThrough(_)
            | PerImprovedResourceType(..)
            | PerMajorTradingPartner(_)
            | PerCityTerrainPair(..)
            | PerSpecialtyDistrict(_)),
        (Player | City, PerReligion(..))
    ],
    YieldPercent: Percent,
    CombatStrength: Flat [
        (Player, HandicapScale { .. })
    ],
    MovementAllowance: Flat,
    UnitProductionPercent: Percent,
    BuildingProductionPercent: Percent,
    DistrictProductionPercent: Percent,
    WonderProductionPercent: Percent,
    PurchaseDiscountPercent: Percent,
    Amenities: Flat [
        (City, PerCompletedDistrict(..))
    ],
    Housing: Flat [
        (City, PerCompletedDistrict(..))
    ],
    SightRange: Flat,
    MaintenanceDiscount: Flat,
    BuilderCharges: Flat,
    InfluencePerTurn: Flat,
    GrowthPercent: Percent,
    LoyaltyPerTurn: Flat,
    EurekaPercent: Percent,
    InspirationPercent: Percent,
    AttackRange: Flat,
    ExtraAttacks: Flat,
    Abilities: Special,
    AirSlots: Flat,
    SpreadCharges: Flat,
    BorderGrowthPercent: Percent,
    HolySiteAdjacency: Flat,
    FaithPurchaseDiscount: Percent,
    PressureRange: Flat,
    PressurePercent: Percent,
    TheologicalStrength: Flat,
    DistrictAdjacencyPercent: Percent [
        (City, PerHighestAllianceLevel(_))
    ],
    HolySiteProductionPercent: Percent,
    SpreadStrength: Percent,
    TradeSent: Yields [
        (City, TradeProgressDifference(_)
            | PerFlatOriginTerrain(..)
            | PerOriginSpecialtyDistrict(_)
            | PerOriginResource(..)
            | PerOriginFollower(_)
            | PerSpecialtyDistrict(_)
            | PerDestinationImprovement(..)
            | PerDestinationResource(..))
    ],
    TradeReceived: Yields [
        (City, PerDestinationImprovement(..)
            | PerDestinationResource(..))
    ],
    GreatPersonPointsPercent: Percent,
    SpyTimePercent: Percent,
    SpyOffense: Flat,
    SpyDefense: Flat,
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
    TradeCapacity: Flat,
    HarvestFaith: Percent,
    Healing: Flat,
    EnemyHealing: Flat,
    NeutralHealing: Flat,
    NavalKillGoldPercent: Percent,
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
    WritingTourismPercent: Percent,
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
    WritingYield: Yields,
    MilitaryToWildcard: Flat,
    MaxWarmongerPercent: Percent,
    MartialLawLoyalty: Flat,
    SupportPercent: Percent,
    AdjacentAntiCavalry: Flat,
    GeneralPointsOnKill: Flat,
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
    // Bombard uses the stock rank even when a leader modifies melee and ranged.
    BombardFormationStrength: Flat,
    ProductionPerCitizenQ8: Flat,
    RiversideProductionPercent: Percent,
    LuxuryAmenities: Flat [(City, ResourceDiversity(crate::ResourceClass::Luxury, _))],
    GarrisonAmenities: Flat,
    ArtifactTourismPercent: Percent,
    ArtTourismPercent: Percent,
    MusicTourismPercent: Percent,
    ArtifactYield: Yields,
    RelicYield: Yields,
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
    IgnoreWounds,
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
    CourtOfLove,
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
            | CourtOfLove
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
    /// Declaration order, before content filtering and channel grouping.
    pub program: u16,
    /// Membership bit for rows that can change on an existing city or unit.
    pub edit_slot: usize,
    pub source: ModifierSource,
    pub def: ModifierDef,
}

impl ModifierDef {
    // Both Limes and Georgia have separate Star Fort and Tsikhe rows.
    // Replacement mapping makes both apply to the Tsikhe (55, 611822).
    pub(crate) fn wall_production(percent: i32) -> [Self; 4] {
        use c6_core::BuildingKind::*;
        [AncientWalls, MedievalWalls, RenaissanceWalls, Tsikhe].map(|wall| {
            Self::new(
                TargetKind::City,
                Channel::BuildingProductionPercent,
                Predicate::ProducingBuilding(wall),
                ModifierOp::AddPercent(percent),
            )
        })
    }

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

/// City, plot and unit tables share these source lists. An edit
/// also revisits prerequisites on other sources, such as a policy requiring
/// a University or its civilization's replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CityChange {
    Building(BuildingKind),
    EmpireBuilding(BuildingKind),
    District(DistrictKind),
    Wonder(WonderKind),
    Governor,
    Religion,
    Patronage,
    Research,
    Age,
    Retirement,
    Coast,
}

impl CityChange {
    fn requirements(p: &Predicate, rules: &Ruleset, add: &mut impl FnMut(Self)) {
        use Predicate::*;
        match p {
            HasExactBuilding(k) => add(Self::Building(*k)),
            HasBuilding(k) => {
                add(Self::Building(*k));
                for b in rules
                    .available_buildings()
                    .filter(|b| b.replaces == Some(*k))
                {
                    add(Self::Building(b.kind));
                }
            }
            HasDistrict(k) => {
                add(Self::District(*k));
                for d in rules
                    .available_districts()
                    .filter(|d| d.replaces == Some(*k))
                {
                    add(Self::District(d.kind));
                }
            }
            SpecialtyDistricts(_) => {
                for d in rules.available_districts().filter(|d| d.specialty) {
                    add(Self::District(d.kind));
                }
            }
            HasWorldWonder => {
                for w in &rules.wonders {
                    add(Self::Wonder(w.kind));
                }
            }
            EstablishedGovernor(_) | EstablishedTitles(_) | EstablishedPromotion(_) => {
                add(Self::Governor)
            }
            SuzerainOf(_) | ReceivesCityStateBonus(_) => add(Self::Patronage),
            HasCivic(_) | HasTech(_) => add(Self::Research),
            GoldenDedication(_) | Age(_) | PlayerEraAtLeast(_) => add(Self::Age),
            Retired(_) => add(Self::Retirement),
            CityOnCoast => add(Self::Coast),
            All(ps) | Any(ps) => {
                for part in ps {
                    Self::requirements(part, rules, add);
                }
            }
            Not(part) => Self::requirements(part, rules, add),
            _ => {}
        }
    }
}

/// Modifiers pre-indexed by `(TargetKind, Channel)` for zero-allocation O(1) slice lookups.
#[derive(Clone, Debug)]
pub struct CompiledModifiers {
    // Section zero holds shared sources. Subsequent sections are indexed by
    // leader ID. Empty buckets occupy one offset, with no per-bucket capacity.
    entries: Vec<CompiledModifier>,
    offsets: Vec<u32>,
    policies: Vec<Vec<usize>>,
    governments: Vec<Vec<usize>>,
    changed_rows: std::collections::HashMap<CityChange, Vec<usize>>,
    pub edit_slots: usize,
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
        // Assign program numbers in the complete catalog. Disabling a pack
        // omits its rows from every runtime index without renumbering others.
        let catalog: &Ruleset = if rules.content == crate::Content::INSTALLED {
            rules
        } else {
            &crate::Content::INSTALLED.compiled().rules
        };
        let mut next = 0u16;
        let mut append =
            |buckets: &mut [Vec<CompiledModifier>], source, list: &[ModifierDef], enabled| {
                for def in list {
                    let program = next;
                    next += 1;
                    if enabled {
                        buckets[Self::index(def)].push(CompiledModifier {
                            program,
                            edit_slot: usize::MAX,
                            source,
                            def: def.clone(),
                        });
                    }
                }
            };
        append(
            &mut buckets,
            ModifierSource::Global,
            &rules.global_modifiers,
            true,
        );
        for belief in &rules.beliefs {
            append(
                &mut buckets,
                ModifierSource::Belief(belief.id, belief.kind),
                &belief.modifiers,
                true,
            );
        }
        for p in &rules.policies {
            append(
                &mut buckets,
                ModifierSource::Policy(p.kind),
                &p.modifiers,
                true,
            );
        }
        for g in &rules.governments {
            append(
                &mut buckets,
                ModifierSource::Government(g.kind),
                &g.modifiers,
                true,
            );
        }
        for b in &catalog.buildings {
            let enabled = rules.content.building_enabled(b.kind);
            append(
                &mut buckets,
                ModifierSource::Building(b.kind),
                &b.modifiers,
                enabled,
            );
            append(
                &mut buckets,
                ModifierSource::EmpireBuilding(b.kind),
                &b.empire_modifiers,
                enabled,
            );
        }
        for d in &catalog.districts {
            append(
                &mut buckets,
                ModifierSource::District(d.kind),
                &d.modifiers,
                rules.content.district_enabled(d.kind),
            );
        }
        for w in &rules.wonders {
            append(
                &mut buckets,
                ModifierSource::Wonder(w.kind),
                &w.modifiers,
                true,
            );
        }
        for u in &rules.units {
            append(
                &mut buckets,
                ModifierSource::Unit(u.kind),
                &u.modifiers,
                true,
            );
        }

        buckets.resize_with((crate::Leader::ALL.len() + 1) * Self::STRIDE, Vec::new);
        for leader in &catalog.leaders {
            let base = (leader.leader as usize + 1) * Self::STRIDE;
            let enabled = rules.leader(Some(leader.leader)).is_some();
            let rows = &mut buckets[base..base + Self::STRIDE];
            append(
                rows,
                ModifierSource::Leader(leader.leader),
                &leader.abilities,
                enabled,
            );
            append(
                rows,
                ModifierSource::Civilization(leader.civilization),
                &leader.civilization_abilities,
                enabled,
            );
        }
        // Promotions are grants to one unit, outside the shared channels.
        for pr in &rules.promotions {
            buckets.push(
                pr.modifiers
                    .iter()
                    .map(|def| {
                        let program = next;
                        next += 1;
                        CompiledModifier {
                            program,
                            edit_slot: usize::MAX,
                            source: ModifierSource::Promotion(pr.kind),
                            def: def.clone(),
                        }
                    })
                    .collect(),
            );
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
        let mut policies = vec![Vec::new(); rules.policies.len()];
        let mut governments = vec![Vec::new(); rules.governments.len()];
        let mut changed_rows = std::collections::HashMap::<CityChange, Vec<usize>>::new();
        let mut edit_slots = 0;
        for (i, m) in entries.iter_mut().enumerate() {
            // One-shot grants are looked up by trigger, never installed in a table.
            if matches!(m.def.op, ModifierOp::Grant(_)) {
                continue;
            }
            match m.source {
                ModifierSource::Policy(k) => policies[k.index()].push(i),
                ModifierSource::Government(k) => governments[k.index()].push(i),
                _ => {}
            }
            if m.def.target == TargetKind::Player && !matches!(m.def.op, ModifierOp::SetFlag(_)) {
                continue;
            }
            use ModifierSource::*;
            if matches!(m.source, Promotion(_) | Unit(_)) {
                continue;
            }
            let mut add = |edit| {
                let rows = changed_rows.entry(edit).or_default();
                if rows.last() != Some(&i) {
                    rows.push(i);
                }
                if m.edit_slot == usize::MAX {
                    m.edit_slot = edit_slots;
                    edit_slots += 1;
                }
            };
            match m.source {
                Building(k) if m.def.target == TargetKind::Player => {
                    add(CityChange::EmpireBuilding(k))
                }
                Building(k) => add(CityChange::Building(k)),
                District(k) => add(CityChange::District(k)),
                EmpireBuilding(k) => add(CityChange::EmpireBuilding(k)),
                Wonder(k) => add(CityChange::Wonder(k)),
                Belief(_, _) => add(CityChange::Religion),
                _ => {}
            }
            CityChange::requirements(&m.def.predicate, rules, &mut add);
        }
        Ok(Self {
            entries,
            offsets,
            policies,
            governments,
            edit_slots,
            changed_rows,
        })
    }

    #[inline]
    pub fn entries(&self) -> &[CompiledModifier] {
        &self.entries
    }

    #[inline]
    fn bucket(&self, index: usize) -> &[CompiledModifier] {
        &self.entries[self.offsets[index] as usize..self.offsets[index + 1] as usize]
    }

    pub fn changed_rows(
        &self,
        edit: CityChange,
        leader: Option<crate::Leader>,
    ) -> impl Iterator<Item = &CompiledModifier> {
        let shared = self.offsets[Self::STRIDE] as usize;
        let base = leader.map_or(0, |id| (id as usize + 1) * Self::STRIDE);
        let local = self.offsets[base] as usize..self.offsets[base + Self::STRIDE] as usize;
        self.changed_rows
            .get(&edit)
            .into_iter()
            .flatten()
            .filter_map(move |&i| (i < shared || local.contains(&i)).then(|| &self.entries[i]))
    }

    pub fn governance(&self, source: ModifierSource) -> impl Iterator<Item = &CompiledModifier> {
        let rows = match source {
            ModifierSource::Policy(k) => &self.policies[k.index()],
            ModifierSource::Government(k) => &self.governments[k.index()],
            _ => unreachable!("expected a policy or government"),
        };
        rows.iter().map(|&i| &self.entries[i])
    }

    pub fn promotion(&self, kind: PromotionKind) -> &[CompiledModifier] {
        self.bucket((crate::Leader::ALL.len() + 1) * Self::STRIDE + kind.index())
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

    /// Shared effects precede leader and civilization effects in every bucket.
    pub fn effects(
        &self,
        leader: Option<crate::Leader>,
        target: TargetKind,
    ) -> impl Iterator<Item = &CompiledModifier> {
        let first = target as usize * Channel::COUNT;
        self.range(leader, first, first + Channel::COUNT)
    }
    pub fn abilities(
        &self,
        leader: Option<crate::Leader>,
    ) -> impl Iterator<Item = &CompiledModifier> {
        self.range(leader, Self::FLAGS, Self::STRIDE)
    }
    fn range(
        &self,
        leader: Option<crate::Leader>,
        start: usize,
        end: usize,
    ) -> impl Iterator<Item = &CompiledModifier> {
        std::iter::once(0)
            .chain(leader.map(|id| (id as usize + 1) * Self::STRIDE))
            .flat_map(move |base| {
                &self.entries
                    [self.offsets[base + start] as usize..self.offsets[base + end] as usize]
            })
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
