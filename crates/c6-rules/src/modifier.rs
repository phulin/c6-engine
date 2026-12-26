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
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TargetKind {
    Player = 0,
    City = 1,
    Plot = 2,
    Unit = 3,
    Combat = 4,
}

impl TargetKind {
    pub const COUNT: usize = 5;
}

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
    UnitAbilities = 22,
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
    LevyDiscount,
    GarrisonLoyalty,
    DistrictAdjacencyFlat,
    LocalYieldPercent,
    GpFavor,
    ForeignWorkPressure,
    TradeCapacity,
    AutomaticTheme,
    MissionaryTerrain,
    MonasticIsolation,
    HarvestFaith,
    Healing,
    GreatPersonPointsFlat,
    JesuitEducation,
    FaithUnit,
    HolySiteBomb,
    ConvertNewCities,
    EnvoyPressure,
    ConversionEnvoys,
    RelicPercent,
    EconomicSlots,
    DiplomaticSlots,
    Appeal,
    ProphetSite,
    DoubleNavalTraining,
    FavorPerSuzerainty,
    MomentScore,
    GreatPersonFlat,
    LoyaltyFloor,
    Martyr,
    PressureRemoval,
    ConversionGold,
    ReligiousTourismPenalty,
    ProtectReligiousTourism,
    ProjectProductionPercent,
    SpaceProductionPercent,
    CityPower,
    TourismPercent,
    Triggered,
}

impl Channel {
    pub const COUNT: usize = Self::Triggered as usize + 1;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RuleFlag {
    IgnoresTerrainCost,
    IgnoresRiverPenalty,
    MoveAfterAttack,
    ScaleCliffs,
    IgnoreHills,
    IgnoreWoods,
    AttackAfterMoving,
    StationaryExtraAttack,
    ExertZoneOfControl,
    Concealed,
    SeeThroughFeatures,
}

/// A grant determines its trigger. The compiler can never register a kill
/// reward for a start-of-game event, even for a user-defined ruleset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ModifierHook {
    GameStart,
    CityFounded,
    UnitDefeated,
    CampCleared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Grant {
    FoundBuilding(BuildingKind),
    StartTech(TechKind),
    StartBoost(TechKind),
    CapitalPopulation(u16),
    CapitalUnit(UnitKind),
    KillCulturePercent(i32),
    KillFaithPercent(i32),
    HealOnKill(i16),
    CampFaith(i32),
    CampHeal(i16),
}

impl Grant {
    pub const fn hook(self) -> ModifierHook {
        use Grant::*;
        match self {
            StartTech(_) | StartBoost(_) => ModifierHook::GameStart,
            FoundBuilding(_) | CapitalPopulation(_) | CapitalUnit(_) => ModifierHook::CityFounded,
            KillCulturePercent(_) | KillFaithPercent(_) | HealOnKill(_) => {
                ModifierHook::UnitDefeated
            }
            CampFaith(_) | CampHeal(_) => ModifierHook::CampCleared,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModifierOp {
    Grant(Grant),
    Add(i32),
    BankruptcyAmenities,
    ParkAmenities,
    ImprovementAmenities(WonderKind, u32, [c6_core::ImprovementKind; 3]),
    GreatWorks,
    AddYields(Yields),
    PerConvertedCity(Yields),
    PerFollowers(Yields, u16),
    PerWonder(Yields),
    PerAdjacentFeature(Feature, Yields),
    PerAdjacentTerrain(Terrain, Yields),
    PerSuzerainty(Yields),
    PerConvertedDistrict(crate::DistrictRole, Yields),
    PerConvertedWonderCity(Yields),
    PerForeignConversion(Yields),
    PerTerritoryTerrain(Terrain, Yields),
    PoweredBuildingBonus(i32),
    AddPercent(i32),
    SetFlag(RuleFlag),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Predicate {
    Always,
    Alliance(crate::Alliance),
    CommonMilitaryEnemy,
    HomeContinent,
    InternationalRoute,
    InWonderCity(WonderKind),
    NearWonder(WonderKind, u32),
    Not(Box<Predicate>),
    AppealAtLeast(i32),
    NearHolySite(u32),
    ReligiousUnit,
    HasWorshipBuilding,
    CityOnCoast,
    OnRiver,
    NearCoast,
    Levied,
    OpponentAge(crate::Age),
    OpponentMinor,
    DifferentReligion,
    ProducingDistrict(crate::DistrictRole),
    ProducingNearRiver,
    WonderEraBetween(Era, Era),
    HasNotImproved,
    HappyCity,
    UnitType(UnitKind),
    GpClass(crate::GreatPersonClass),
    MilitaryAdvisory(bool),
    Patronage(bool),
    IsCapital,
    CityPowered,
    Age(crate::Age),
    GoldenDedication(crate::Dedication),
    Builder,
    Settler,
    MilitaryUnit,
    HasGovernor,
    SpecialtyDistricts(u8),
    ProducingWalls,
    WonderEraAtMost(Era),
    FriendlyTerritory,
    SpreadsReligion,
    ResourceShortage,
    Formation(crate::MilitaryFormation),
    CityLoyalty { min: i16, max: i16 },
    AtWar,
    HasDistrict(DistrictKind),
    HasBuilding(BuildingKind),
    HasTech(TechKind),
    HasCivic(CivicKind),
    Terrain(Terrain),
    Feature(Feature),
    Improvement(c6_core::ImprovementKind),
    ImprovedResource(crate::ResourceClass),
    RiverHolySite,
    NoSpecialtyDistrict,
    DistrictRole(crate::DistrictRole),
    FollowsFoundedReligion,
    ForeignCityFollowingReligion,
    Hills,
    UnitDomain(Domain),
    UnitClass(UnitClass),
    UnitEraAtMost(Era),
    CombatAttacking,
    CombatDefending,
    CombatMethod(AttackMode),
    CombatVsUnitClass(UnitClass),
    CombatVsCityOrDistrict,
    CombatVsWounded,
    CombatVsDomain(Domain),
    CombatVsFortified,
    CombatOnRoughTerrain,
    CombatOnDistrictOrCity,
    CombatVsBarbarian,
    All(Vec<Predicate>),
    Any(Vec<Predicate>),
}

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
    pub fn grant(grant: Grant, predicate: Predicate) -> Self {
        let target = match grant.hook() {
            ModifierHook::GameStart => TargetKind::Player,
            ModifierHook::CityFounded => TargetKind::City,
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
}

impl CompiledModifiers {
    #[inline]
    const fn bucket_index(target: TargetKind, channel: Channel) -> usize {
        (target as usize) * Channel::COUNT + (channel as usize)
    }

    const HOOKS: usize = TargetKind::COUNT * Channel::COUNT;
    const STRIDE: usize = Self::HOOKS + ModifierHook::CampCleared as usize + 1;

    fn index(def: &ModifierDef) -> usize {
        match def.op {
            ModifierOp::Grant(g) => Self::HOOKS + g.hook() as usize,
            _ => Self::bucket_index(def.target, def.channel),
        }
    }

    pub fn compile(rules: &Ruleset) -> Self {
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
        Self {
            entries,
            offsets,
            promotion_sources,
        }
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
        let index = Self::HOOKS + hook as usize;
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
    pub fn may_modify_unit(&self, channel: Channel, learned: &c6_core::BitMask192) -> bool {
        self.promotion_sources[Self::bucket_index(TargetKind::Unit, channel)]
            .as_ref()
            .is_none_or(|mask| mask.intersects(learned))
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
    pub modifiers: CompiledModifiers,
    /// Generic production candidates in catalog order. Unique units come from player unlocks.
    pub trainable_units: Vec<UnitKind>,
    pub embark_tech: Option<TechKind>,
    pub embark_speed_techs: c6_core::BitMask128,
    pub ocean_tech: Option<TechKind>,
    pub flanking_civic: Option<CivicKind>,
}

impl CompiledRules {
    pub fn new(rules: Ruleset) -> Self {
        let modifiers = CompiledModifiers::compile(&rules);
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
        Self {
            trainable_units,
            rules,
            modifiers,
            embark_tech,
            embark_speed_techs,
            ocean_tech,
            flanking_civic,
        }
    }
}

impl std::ops::Deref for CompiledRules {
    type Target = Ruleset;
    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.rules
    }
}
