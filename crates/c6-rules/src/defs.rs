//! Pure data definitions for all Civilization VI ruleset content.
//! Every gameplay capability is encoded as data here rather than hardcoded
//! `match UnitKind` branches inside simulation code.

use crate::modifier::ModifierDef;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Alliance {
    Economic,
    Research,
    Cultural,
    Religious,
    Military,
}

impl Alliance {
    pub fn trade_bonus(self) -> Yields {
        match self {
            Self::Economic => Yields::whole(0, 0, 4, 0, 0, 0),
            Self::Research => Yields::whole(0, 0, 0, 2, 0, 0),
            Self::Cultural => Yields::whole(0, 0, 0, 0, 2, 0),
            Self::Religious => Yields::whole(0, 0, 0, 0, 0, 2),
            Self::Military => Yields::ZERO,
        }
    }
}

use c6_core::{
    BitMask128, BuildingKind, CivicKind, DistrictKind, GovernmentKind, ImprovementKind, PolicyKind,
    ProjectKind, PromotionKind, ResourceKind, TechKind, UnitKind, WonderKind, Yields,
};
use serde::{Deserialize, Serialize};

/// Stock Difficulties collection order, used by LinearScaleFromDefaultHandicap.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Difficulty {
    Settler,
    Chieftain,
    Warlord,
    #[default]
    Prince,
    King,
    Emperor,
    Immortal,
    Deity,
}

/// Remaining starting units deferred until City Center creation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundingGrants {
    pub builders: u8,
    pub settlers: u8,
    pub traders: u8,
    pub guards: u8,
}

impl Difficulty {
    /// Returns opening Warriors and deferred city-center grants. Extra
    /// Warrior rows grow by one per difficulty step. Deferred rows add
    /// floor(steps * 0.5) to their first unit from King and Emperor.
    pub const fn ancient_major(self, human: bool) -> (u8, FoundingGrants) {
        let steps = if human {
            0
        } else {
            (self as u8).saturating_sub(Self::Prince as u8)
        };
        (
            1 + steps,
            FoundingGrants {
                builders: steps.div_ceil(2),
                settlers: steps / 2,
                traders: 0,
                guards: 0,
            },
        )
    }
    /// BonusMinorStartingUnits and StartingBuildings (Ancient).
    pub const fn ancient_minor(self) -> (u8, bool) {
        (
            2 + (self as u8).saturating_sub(Self::King as u8),
            self as u8 >= Self::Immortal as u8,
        )
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Age {
    Dark,
    #[default]
    Normal,
    Golden,
    Heroic,
}

impl Age {
    pub fn is_golden(self) -> bool {
        matches!(self, Self::Golden | Self::Heroic)
    }
}

mod dedication;
pub use dedication::Dedication;

#[repr(u8)]
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Era {
    #[default]
    Ancient = 0,
    Classical = 1,
    Medieval = 2,
    Renaissance = 3,
    Industrial = 4,
    Modern = 5,
    Atomic = 6,
    Information = 7,
    Future = 8,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MilitaryFormation {
    #[default]
    Single,
    Corps,
    Army,
}

impl MilitaryFormation {
    pub const fn resource_multiplier(self) -> i32 {
        match self {
            Self::Single => 1,
            Self::Corps => 2,
            Self::Army => 3,
        }
    }

    pub const fn cost_percent(self) -> i32 {
        match self {
            Self::Single => 100,
            Self::Corps => 150,
            Self::Army => 200,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Domain {
    #[default]
    Land = 0,
    Sea = 1,
    Air = 2,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UnitClass {
    #[default]
    Melee = 0,
    Ranged = 1,
    AntiCavalry = 2,
    LightCavalry = 3,
    HeavyCavalry = 4,
    Siege = 5,
    Recon = 6,
    NavalMelee = 7,
    NavalRanged = 8,
    NavalRaider = 9,
    NavalCarrier = 10,
    AirFighter = 11,
    AirBomber = 12,
    Civilian = 13,
    Religious = 14,
    Support = 15,
    Apostle = 16,
    Monk = 17,
    Spy = 18,
    RockBand = 19,
    GiantDeathRobot = 20,
    Nihang = 21,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FormationClass {
    #[default]
    LandCombat = 0,
    Civilian = 1,
    Support = 2,
    Naval = 3,
    Air = 4,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AttackMode {
    Melee = 0,
    Ranged = 1,
    Bombard = 2,
    Theological = 3,
}

mod terrain;
pub use terrain::{Feature, Terrain};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResourceClass {
    Bonus = 0,
    Luxury = 1,
    Strategic = 2,
    Artifact = 3,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PolicySlotKind {
    Military = 0,
    Economic = 1,
    Diplomatic = 2,
    Wildcard = 3,
    GreatPerson = 4,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlunderKind {
    None = 0,
    Gold = 1,
    Faith = 2,
    Heal = 3,
    Science = 4,
    Culture = 5,
}

impl PlunderKind {
    pub(crate) const fn stock_amount(self) -> u16 {
        match self {
            Self::None => 0,
            Self::Gold | Self::Heal => 50,
            Self::Science | Self::Faith | Self::Culture => 25,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BeliefKind {
    Pantheon = 0,
    Founder = 1,
    Follower = 2,
    Worship = 3,
    Enhancer = 4,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GovernorKind {
    Magnus = 0,
    Pingala = 1,
    Victor = 2,
    Liang = 3,
    Amani = 4,
    Moksha = 5,
    Reyna = 6,
    Ibrahim = 7,
}

impl GovernorKind {
    pub const COUNT: usize = 8;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Magnus,
        Self::Pingala,
        Self::Victor,
        Self::Liang,
        Self::Amani,
        Self::Moksha,
        Self::Reyna,
        Self::Ibrahim,
    ];
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GreatPersonClass {
    General = 0,
    Scientist = 1,
    Merchant = 2,
    Prophet = 3,
    Writer = 4,
    Artist = 5,
    Musician = 6,
    Engineer = 7,
    Admiral = 8,
    Comandante = 9,
}

impl GreatPersonClass {
    pub const COUNT: usize = 10;
    pub const ALL: [Self; Self::COUNT] = [
        Self::General,
        Self::Scientist,
        Self::Merchant,
        Self::Prophet,
        Self::Writer,
        Self::Artist,
        Self::Musician,
        Self::Engineer,
        Self::Admiral,
        Self::Comandante,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeliefDef {
    pub id: c6_core::BeliefId,
    pub key: String,
    pub name: String,
    pub kind: BeliefKind,
    pub free_unit: Option<UnitKind>,
    pub worship_building: Option<BuildingKind>,
    pub modifiers: Vec<ModifierDef>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitFlags {
    pub paradrop: bool,
    pub bypass_combat: bool,
    /// CLASS_AIRCRAFT and CLASS_OBSERVATION see through features and terrain.
    pub unobstructed_view: bool,
    pub observation: bool,
    pub drone: bool,
    pub grants_land_movement: bool,
    pub forward_observer: bool,
    pub targeting_assist: bool,
    pub unique: bool,
    pub untrainable: bool,
    pub faith_purchase: bool,
    /// The stock explorer pseudo-yield is narrower than the Recon promotion class.
    pub explorer: bool,
    pub ram: bool,
    pub siege_tower: bool,
    pub engineer: bool,
    pub wmd_capable: bool,
    pub spy: bool,
    pub can_create_park: bool,
    pub exerts_zoc: bool,
    #[serde(default)]
    pub concealed: bool,
    #[serde(default)]
    pub detects_concealed: bool,
    #[serde(default)]
    pub advanced_pillaging: bool,
    #[serde(default)]
    pub fights_embarked: bool,
    #[serde(default)]
    pub major_civ_only: bool,
    #[serde(default)]
    pub anti_air_class: bool,
    #[serde(default)]
    pub ability_tags: crate::AbilityTags,
    pub ignores_zoc: bool,
    pub can_found_city: bool,
    pub can_improve: bool,
    pub can_capture_cities: bool,
    pub capturable_civilian: bool,
    /// Ignore the movement surcharge. Combat river penalties and ZoC are independent.
    #[serde(default)]
    pub ignores_rivers: bool,
    pub ignores_hills: bool,
    pub ignores_woods: bool,
    pub can_attack_after_moving: bool,
    pub is_trader: bool,
    #[serde(default)]
    pub can_transfer_to_city: bool,
    #[serde(default)]
    pub protects_traders: bool,
    pub force_retreat: bool,
    pub free_promotion: bool,
    pub basilikoi_cavalry: bool,
    #[serde(default)]
    pub ordu_ranged_cavalry: bool,
    pub can_spread_religion: bool,
    #[serde(default)]
    pub evangelize_belief: bool,
    pub launch_inquisition: bool,
    pub requires_inquisition: bool,
    pub theological_attack: bool,
    pub can_found_religion: bool,
    pub ignores_closed_borders: bool,
}

/// Prize Ships retains the defeated unit type. Eagle Warriors specify a replacement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombatCapture {
    Original,
    Replace(UnitKind),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitDef {
    /// Civilization trait and replaced unit when no playable leader supplies the unlock.
    pub civilization_replacement: Option<(crate::Civilization, UnitKind)>,
    #[serde(default)]
    pub combat_capture: Option<CombatCapture>,
    #[serde(default)]
    pub great_person: bool,
    /// XP2 definition order, distinct from our stable entity IDs.
    pub collection_index: u8,
    /// Rebellion tag after applying the forbidden AI tags.
    pub rebel_role: Option<crate::barbarians::RecruitTag>,
    #[serde(default)]
    pub recruit_tags: crate::barbarians::RecruitTags,
    #[serde(default)]
    pub early_embark: Option<TechKind>,
    pub creates_work: Option<WorkKind>,
    pub promotion_class: UnitClass,
    pub kind: UnitKind,
    pub key: String,
    pub name: String,
    pub era: Era,
    pub domain: Domain,
    pub class: UnitClass,
    pub formation: FormationClass,
    pub base_movement: u8,
    pub sight: u8,
    pub melee: i16,
    pub ranged: i16,
    pub bombard: i16,
    pub anti_air: i16,
    pub air_slots: u8,
    pub religious_strength: i16,
    pub religious_heal: i16,
    pub wonder_training: Option<(WonderKind, crate::training::Training)>,
    pub range: u8,
    /// Production cost in whole hammers (stored *100 in economy calculations).
    pub cost: i32,
    /// Faith purchase cost in whole faith (`0` if not faith-purchasable).
    pub faith_cost: i32,
    /// Additional production cost per previously trained/purchased copy (e.g. +30 Settler, +4 Builder).
    pub cost_progression: i32,
    #[serde(default)]
    pub progress_target_percent: Option<u16>,
    #[serde(default)]
    pub city_state_unlock: Option<crate::CityState>,
    /// Population consumed on completion (`1` for Settler, requires pop >= 2).
    pub population_cost: u8,
    /// Gold maintenance per turn (whole gold).
    pub maintenance: i32,
    #[serde(default)]
    pub blast_resistance: u8,
    #[serde(default)]
    pub fallout_resistance: u8,
    #[serde(default)]
    pub build_charges: bool,
    /// Build/spread charges (`0` for normal combat units).
    pub charges: u8,
    pub religion_evict_percent: u8,
    #[serde(alias = "faith_building")]
    pub prereq_building: Option<BuildingKind>,
    pub prereq_tech: Option<TechKind>,
    pub prereq_civic: Option<CivicKind>,
    pub prereq_resource: Option<ResourceKind>,
    pub resource_cost: u16,
    pub resource_upkeep: u8,
    pub obsolete_tech: Option<TechKind>,
    pub obsolete_civic: Option<CivicKind>,
    pub upgrade_to: Option<UnitKind>,
    pub flags: UnitFlags,
    pub modifiers: Vec<ModifierDef>,
}

impl UnitDef {
    /// Units initialized with the city's religion, including Warrior Monks.
    pub const fn tracks_religion(&self) -> bool {
        self.religious_strength > 0 || matches!(self.promotion_class, UnitClass::Monk)
    }
    // The six primary formation slots share one combat layer. The three
    // other layers each have their own civilian slot.
    pub const PRIMARY: u16 = 0b1_0001_1111;
    pub const TRADE: u16 = 1 << 5;
    pub const SPY: u16 = 1 << 6;
    pub const RELIGIOUS: u16 = 1 << 7;

    #[inline]
    pub fn stack_bit(&self) -> u16 {
        if self.flags.is_trader {
            Self::TRADE
        } else if self.flags.spy {
            Self::SPY
        } else if self.class == UnitClass::Religious {
            Self::RELIGIOUS
        } else if self.formation == FormationClass::Civilian && self.domain == Domain::Sea {
            // AreTheSameType compares both formation and domain. A Great
            // Admiral and a Builder can end their turns in the same city.
            1 << 8
        } else {
            1 << self.formation as u8
        }
    }

    #[inline]
    pub fn layer_mask(&self) -> u16 {
        let bit = self.stack_bit();
        if bit & Self::PRIMARY != 0 {
            Self::PRIMARY
        } else {
            bit
        }
    }

    /// Unit::Manager::AreTheSameType. The caller selects the map layer.
    /// A district's production check instead compares formation alone.
    pub fn shares_stack_slot(&self, other: &Self) -> bool {
        self.domain != Domain::Air
            && self.domain == other.domain
            && !self.flags.is_trader
            && !other.flags.is_trader
            && self.formation == other.formation
    }

    /// CanCapture defaults to true for support units and Rock Bands.
    pub fn can_capture_on_entry(&self) -> bool {
        self.on_primary_layer()
            && self.domain != Domain::Air
            && (self.formation != FormationClass::Civilian
                || self.promotion_class == UnitClass::RockBand)
    }

    /// Stock primary-layer civilians outside UnitCaptures have
    /// CanRetreatWhenCaptured (including Rock Bands and Archaeologists).
    pub fn retreats_when_captured(&self) -> bool {
        self.on_primary_layer()
            && self.formation == FormationClass::Civilian
            && !self.flags.capturable_civilian
    }

    /// Placement uses separate layers for traders, spies and religious units.
    pub fn on_primary_layer(&self) -> bool {
        self.stack_bit() & Self::PRIMARY != 0
    }

    /// UnitActivateImprovement excludes trade units and CLASS_RELIGIOUS_ALL.
    /// Great Prophets belong to the civilian class, outside this tag.
    pub fn activates_on_entry(&self) -> bool {
        !self.flags.is_trader && self.class != UnitClass::Religious
    }

    /// Static eligibility. Player unlocks and city requirements are checked at selection time.
    #[inline]
    pub fn trainable(&self) -> bool {
        self.cost > 0 && !self.flags.untrainable && !self.flags.faith_purchase
    }

    #[inline]
    pub const fn is_combat(&self) -> bool {
        self.melee > 0 || self.ranged > 0 || self.bombard > 0
    }

    #[inline]
    pub const fn supports_attack_mode(&self, mode: AttackMode) -> bool {
        match mode {
            AttackMode::Melee => {
                !matches!(self.domain, Domain::Air)
                    && self.melee > self.ranged
                    && self.melee > self.bombard
            }
            AttackMode::Ranged => self.ranged > 0 && self.range > 0,
            AttackMode::Bombard => self.bombard > 0 && self.range > 0,
            AttackMode::Theological => self.flags.theological_attack,
        }
    }
}

mod districts;
pub use districts::*;

mod improvements;
pub use improvements::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarvestDef {
    pub tech: TechKind,
    pub yields: Yields,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceDef {
    #[serde(default)]
    pub sea_resource: bool,
    #[serde(default)]
    pub water_improvement: Option<ImprovementKind>,
    /// PowerProvided × CO2perkWh, before unit and technology discounts.
    #[serde(default)]
    pub co2_per_resource: i32,
    pub extraction: i32,
    pub harvest: Option<HarvestDef>,
    pub kind: ResourceKind,
    pub key: String,
    pub name: String,
    pub class: ResourceClass,
    pub reveal_tech: Option<TechKind>,
    pub amenities: u8,
    #[serde(default)]
    pub reveal_civic: Option<CivicKind>,
    pub improvement: ImprovementKind,
    pub yields: Yields,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TechDef {
    #[serde(default)]
    pub random_costs: Option<[i32; 2]>,
    #[serde(default)]
    pub victory_points: u16,
    #[serde(default)]
    pub grants_promotion: Option<PromotionKind>,
    #[serde(default)]
    pub urban_defenses: i16,
    #[serde(default)]
    pub has_boost: bool,
    /// Definition order in the game data, independent of serialized TechKind IDs.
    pub collection_index: u16,
    pub critical: bool,
    pub kind: TechKind,
    pub key: String,
    pub name: String,
    pub era: Era,
    pub cost: i32,
    pub prereqs: BitMask128,
    pub prerequisite_order: Vec<u8>,
    pub repeatable: bool,
    #[serde(default)]
    pub barbarian_free: bool,
    pub allows_embark: bool,
    pub allows_ocean: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CivicDef {
    #[serde(default)]
    pub random_costs: Option<[i32; 2]>,
    #[serde(default)]
    pub victory_points: u16,
    #[serde(default)]
    pub favor: i32,
    #[serde(default)]
    pub has_boost: bool,
    #[serde(default)]
    pub collection_index: u16,
    pub kind: CivicKind,
    pub key: String,
    pub name: String,
    pub era: Era,
    pub cost: i32,
    pub prereqs: BitMask128,
    pub prerequisite_order: Vec<u8>,
    pub repeatable: bool,
    #[serde(default)]
    pub barbarian_free: bool,
    pub grants_spy: bool,
    pub unlocks_flanking: bool,
    pub enforces_borders: bool,
    #[serde(default)]
    pub enables_embassies: bool,
    pub unlocks_formation: Option<MilitaryFormation>,
    pub grants_random_agenda: bool,
    pub envoy_grant: u8,
    pub trade_routes: u8,
    pub governor_titles: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolicyRestriction {
    None,
    DarkAge(Era, Era),
    Government(GovernmentKind),
    Legacy(GovernmentKind),
    /// Preserve the numeric ID of a policy deleted by the expansion.
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyDef {
    #[serde(default)]
    pub requires_available_person: Option<GreatPersonClass>,
    pub restriction: PolicyRestriction,
    pub alternate_obsolete_civic: Option<CivicKind>,
    pub kind: PolicyKind,
    pub key: String,
    pub name: String,
    pub slot: PolicySlotKind,
    pub prereq_civic: Option<CivicKind>,
    pub obsolete_civic: Option<CivicKind>,
    pub modifiers: Vec<ModifierDef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentDef {
    #[serde(default)]
    pub other_government_intolerance: i32,
    pub tier: u8,
    pub influence: u16,
    pub influence_threshold: u16,
    pub envoys: u8,
    pub favor: i32,
    pub kind: GovernmentKind,
    pub key: String,
    pub name: String,
    pub prereq_civic: Option<CivicKind>,
    pub military_slots: u8,
    pub economic_slots: u8,
    pub diplomatic_slots: u8,
    pub wildcard_slots: u8,
    pub modifiers: Vec<ModifierDef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WonderDef {
    /// Position among buildings and wonders in the XP2 collection.
    pub collection_index: u16,
    /// Static plot defense and fortification turns granted on arrival.
    pub defense_bonus: i32,
    pub grant_fortification: u8,
    pub obsolete_start: Option<Era>,
    /// A permanent grant to matching units when the wonder or unit is acquired.
    pub grants_promotion: Option<c6_core::PromotionKind>,
    pub extra_person_charge: Option<GreatPersonClass>,
    pub work_slots: u8,
    pub collection: crate::works::Collection,
    pub adjacent_capital: bool,
    pub envoys_per_local_wonder: u16,
    pub prevents_floods: bool,
    #[serde(default)]
    pub rewards: Vec<crate::WonderReward>,
    /// Low byte for flat terrain, high byte for hills.
    pub terrain_mask: u16,
    pub feature_mask: u16,
    pub bridge: bool,
    pub canal: bool,
    pub requires_religion: bool,
    pub requires_adjacent_land: bool,
    pub excludes_lakes: bool,
    pub must_be_lake: bool,
    pub coastal: bool,
    pub river: bool,
    pub mountain: bool,
    pub adjacent_district: Option<DistrictKind>,
    pub adjacent_resource: Option<ResourceKind>,
    pub adjacent_improvement: Option<ImprovementKind>,
    pub requires: Vec<BuildingKind>,
    pub kind: WonderKind,
    pub key: String,
    pub name: String,
    pub era: Era,
    pub cost: i32,
    pub prereq_tech: Option<TechKind>,
    pub prereq_civic: Option<CivicKind>,
    pub yields: Yields,
    pub amenities: i32,
    pub housing: i32,
    pub modifiers: Vec<ModifierDef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromotionDef {
    pub spy: Option<crate::SpyEffect>,
    pub concert: Option<crate::ConcertEffect>,
    /// At least one parent must be learned. Empty for roots.
    pub parents: Vec<PromotionKind>,
    pub kind: PromotionKind,
    pub key: String,
    pub name: String,
    pub unit_class: UnitClass,
    pub tier: u8,
    pub modifiers: Vec<ModifierDef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpaceProject {
    EarthSatellite,
    MoonLanding,
    MarsColony,
    Expedition,
    LagrangeLaser(ResourceKind),
    TerrestrialLaser,
}

impl SpaceProject {
    pub const DISTANCE: u16 = 50;
    /// Victory compares fixed-point science points, so whole light-years
    /// must reach the ceiling of the scaled threshold (34 on Quick).
    pub fn distance(speed: crate::GameSpeed) -> u16 {
        ((speed.adjust_q8(i32::from(Self::DISTANCE) * 256) + 255) >> 8) as u16
    }
    pub const LASER_ALUMINUM: i32 = 30;
    pub const LASER_POWER: u16 = 5;
    /// All three internal rocket buildings cost one Production.
    pub const ROCKET_COST: i32 = 1;

    /// Repeatable stations require a launched expedition.
    pub const fn required_stage(self) -> u8 {
        match self {
            Self::EarthSatellite => 0,
            Self::MoonLanding => 1,
            Self::MarsColony => 2,
            Self::Expedition => 3,
            Self::LagrangeLaser(_) | Self::TerrestrialLaser => 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDef {
    /// Project collection order is distinct from the simulator's stable IDs.
    #[serde(default)]
    pub collection_index: u16,
    #[serde(default)]
    pub prerequisite: Option<ProjectKind>,
    /// Awarded once per enrolled aid request, independent of its target.
    #[serde(default)]
    pub aid_score: i32,
    /// An active competition unlocks the project and awards the given completion score.
    #[serde(default)]
    pub competition: Option<(crate::CompetitionKind, i32)>,
    #[serde(default)]
    pub repair_outer_defenses: bool,
    #[serde(default)]
    pub plant: Option<PlantProject>,
    #[serde(default)]
    pub prereq_civic: Option<CivicKind>,
    /// Sequestered carbon (before /1000) and diplomatic favor on completion.
    #[serde(default)]
    pub recapture: Option<(i32, i32)>,
    #[serde(default)]
    pub activity: Option<DistrictActivity>,
    /// MaxPlayerInstances = 1 includes work underway in another city.
    #[serde(default)]
    pub once_per_player: bool,
    /// Cost at full game progress as a percentage of base cost.
    #[serde(default)]
    pub progress_target_percent: Option<u16>,
    /// Local pressure per citizen while this is the active production order.
    #[serde(default)]
    pub citizen_pressure_q8: i16,
    #[serde(default)]
    pub completion_loyalty: i16,
    pub weapon: Option<WeaponProject>,
    pub kind: ProjectKind,
    pub key: String,
    pub name: String,
    pub district: DistrictKind,
    pub cost: i32,
    pub prereq_tech: Option<TechKind>,
    pub space: Option<SpaceProject>,
}

/// The yields produced by the stock district project conversions.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectYield {
    Gold,
    Faith,
    Science,
    Culture,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DistrictActivity {
    pub conversion: Option<(ProjectYield, u8)>,
    pub points: Vec<(GreatPersonClass, u8)>,
    pub points_target_percent: u16,
    pub fully_powered: bool,
    pub religious_pressure_percent: i16,
    pub amenities: i8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IndustryEffect {
    Growth,
    Military,
    Civilian,
    Buildings,
    Gold,
    Science,
    Faith,
    Culture,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndustryRules {
    pub corporation: ImprovementKind,
    pub products: Vec<(ProjectKind, ResourceKind, crate::works::Product)>,
    pub kind: ImprovementKind,
    pub effects: Vec<Option<IndustryEffect>>,
    /// Which local production modifier targets each build queue entry.
    pub unit_effects: Vec<Option<IndustryEffect>>,
}

impl IndustryRules {
    pub fn enterprise(&self, k: ImprovementKind) -> bool {
        k == self.kind || k == self.corporation
    }
    pub fn product(&self, project: ProjectKind) -> Option<(ResourceKind, crate::works::Product)> {
        self.products
            .iter()
            .find(|(p, _, _)| *p == project)
            .map(|&(_, k, p)| (k, p))
    }
}

mod ruleset;
pub use ruleset::{Content, Ruleset};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Device {
    Nuclear,
    Thermonuclear,
}

impl Device {
    pub const fn radius(self) -> u32 {
        self as u32 + 1
    }
    pub const fn duration(self) -> u32 {
        self.radius() * 10
    }
    pub const fn range(self) -> u32 {
        12 + self as u32 * 3
    }
    pub const fn upkeep(self) -> i32 {
        14 + self as i32 * 2
    }
    pub const fn cost(self) -> i32 {
        self.radius() as i32 * 10
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeaponProject {
    Unlock(Device),
    Produce(Device, ResourceKind),
}

#[derive(Hash, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkKind {
    Writing,
    Art,
    Music,
    Relic,
    Artifact,
    Product(crate::works::Product, u8),
}

impl WorkKind {
    pub fn yield_and_tourism(self) -> (Yields, i32) {
        match self {
            Self::Writing => (Yields::whole(0, 0, 0, 0, 2, 0), 2),
            Self::Art => (Yields::whole(0, 0, 0, 0, 3, 0), 2),
            Self::Music => (Yields::whole(0, 0, 0, 0, 4, 0), 4),
            Self::Relic => (Yields::whole(0, 0, 0, 0, 0, 4), 8),
            Self::Product(product, _) => (product.output(), 1),
            Self::Artifact => (Yields::whole(0, 0, 0, 0, 3, 0), 3),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NaturalWonderDef {
    pub site: crate::natural::Landmark,
    pub name: String,
    pub volcano: bool,
    pub eruption: Option<crate::disasters::Source>,
    pub adjacent: Yields,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlantProject {
    Recommission(BuildingKind),
    Convert {
        consume: [BuildingKind; 2],
        create: BuildingKind,
    },
    Decommission(BuildingKind),
}
