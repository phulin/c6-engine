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
    CampFaith,
    CampHeal,
    HarvestFaith,
    Healing,
    KillFaith,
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
}

impl Channel {
    pub const COUNT: usize = Self::TourismPercent as usize + 1;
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModifierOp {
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

/// Modifiers pre-indexed by `(TargetKind, Channel)` for zero-allocation O(1) slice lookups.
#[derive(Clone, Debug)]
pub struct CompiledModifiers {
    buckets: Vec<Vec<CompiledModifier>>,
    // Isolate optional trait effects, keeping the neutral path independent of roster size.
    traits: Vec<Vec<CompiledModifier>>,
    /// Fast rejection for channels sourced entirely by promotions. A mixed
    /// channel must still run the standard predicate evaluator.
    promotion_sources: Vec<Option<c6_core::BitMask192>>,
}

impl CompiledModifiers {
    #[inline]
    const fn bucket_index(target: TargetKind, channel: Channel) -> usize {
        (target as usize) * Channel::COUNT + (channel as usize)
    }

    pub fn compile(rules: &Ruleset) -> Self {
        let mut buckets = vec![Vec::new(); TargetKind::COUNT * Channel::COUNT];
        let mut push = |source: ModifierSource, list: &[ModifierDef]| {
            for def in list {
                let idx = Self::bucket_index(def.target, def.channel);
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
        let stride = TargetKind::COUNT * Channel::COUNT;
        let mut traits = vec![Vec::new(); rules.leaders.len() * stride];
        for (i, leader) in rules.leaders.iter().enumerate() {
            for (source, effects) in [
                (ModifierSource::Leader(leader.leader), &leader.abilities),
                (
                    ModifierSource::Civilization(leader.civilization),
                    &leader.civilization_abilities,
                ),
            ] {
                for def in effects {
                    let idx = i * stride + Self::bucket_index(def.target, def.channel);
                    traits[idx].push(CompiledModifier {
                        source,
                        def: def.clone(),
                    });
                }
            }
        }
        Self {
            buckets,
            promotion_sources,
            traits,
        }
    }

    #[inline]
    pub fn traits(
        &self,
        leader: Option<crate::Leader>,
        target: TargetKind,
        channel: Channel,
    ) -> &[CompiledModifier] {
        let Some(id) = leader else { return &[] };
        let idx =
            id as usize * TargetKind::COUNT * Channel::COUNT + Self::bucket_index(target, channel);
        self.traits.get(idx).map_or(&[], Vec::as_slice)
    }

    #[inline]
    pub fn may_modify_unit(&self, channel: Channel, learned: &c6_core::BitMask192) -> bool {
        self.promotion_sources[Self::bucket_index(TargetKind::Unit, channel)]
            .as_ref()
            .is_none_or(|mask| mask.intersects(learned))
    }

    #[inline]
    pub fn slice(&self, target: TargetKind, channel: Channel) -> &[CompiledModifier] {
        &self.buckets[Self::bucket_index(target, channel)]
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
    pub ocean_tech: Option<TechKind>,
    pub flanking_civic: Option<CivicKind>,
}

impl CompiledRules {
    pub fn new(rules: Ruleset) -> Self {
        let modifiers = CompiledModifiers::compile(&rules);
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
