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

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dedication {
    FreeInquiry,
    PenBrushAndVoice,
    Monumentality,
    ExodusOfTheEvangelists,
}

impl Dedication {
    pub const ALL: [Self; 4] = [
        Self::FreeInquiry,
        Self::PenBrushAndVoice,
        Self::Monumentality,
        Self::ExodusOfTheEvangelists,
    ];
}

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

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Terrain {
    #[default]
    Grassland = 0,
    Plains = 1,
    Desert = 2,
    Tundra = 3,
    Snow = 4,
    Coast = 5,
    Ocean = 6,
    Mountain = 7,
}

impl Terrain {
    pub const COUNT: usize = 8;

    #[inline]
    pub const fn is_water(self) -> bool {
        matches!(self, Self::Coast | Self::Ocean)
    }

    #[inline]
    pub const fn is_passable_land(self) -> bool {
        !self.is_water() && !matches!(self, Self::Mountain)
    }

    /// Stock Gathering Storm base terrain yields (in hundredths).
    #[inline]
    pub const fn base_yields(self) -> Yields {
        match self {
            Self::Grassland => Yields::whole(2, 0, 0, 0, 0, 0),
            Self::Plains => Yields::whole(1, 1, 0, 0, 0, 0),
            Self::Desert => Yields::ZERO,
            Self::Tundra => Yields::whole(1, 0, 0, 0, 0, 0),
            Self::Snow => Yields::ZERO,
            Self::Coast => Yields::whole(1, 0, 1, 0, 0, 0),
            Self::Ocean => Yields::whole(1, 0, 0, 0, 0, 0),
            Self::Mountain => Yields::ZERO,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Feature {
    #[default]
    None = 0,
    Woods = 1,
    Rainforest = 2,
    Marsh = 3,
    Floodplains = 4,
    Ice = 5,
    Oasis = 6,
    Reef = 7,
    VolcanicSoil = 8,
    Lake = 9,
    Volcano = 10,
}

impl Feature {
    /// Additional movement cost (whole points) for entering a tile with this feature.
    #[inline]
    pub const fn movement_surcharge(self) -> u32 {
        match self {
            Self::Woods | Self::Rainforest | Self::Marsh | Self::Reef => 1,
            _ => 0,
        }
    }

    /// Combat defense modifier for defending on this feature.
    #[inline]
    pub const fn defense_modifier(self) -> i32 {
        match self {
            Self::Woods | Self::Rainforest => 3,
            Self::Marsh | Self::Floodplains => -2,
            _ => 0,
        }
    }

    /// Whether this feature blocks line of sight (like hills).
    #[inline]
    pub const fn blocks_sight(self) -> bool {
        matches!(self, Self::Woods | Self::Rainforest)
    }

    #[inline]
    pub const fn yields_on(self, terrain: Terrain) -> Yields {
        match (self, terrain) {
            (Self::Floodplains, Terrain::Grassland | Terrain::Plains) => Yields::ZERO,
            _ => self.yield_delta(),
        }
    }

    #[inline]
    pub const fn yield_delta(self) -> Yields {
        match self {
            Self::Woods => Yields::whole(0, 1, 0, 0, 0, 0),
            Self::Rainforest => Yields::whole(1, 0, 0, 0, 0, 0),
            Self::Marsh => Yields::whole(1, 0, 0, 0, 0, 0),
            Self::Floodplains => Yields::whole(3, 0, 0, 0, 0, 0),
            Self::Oasis => Yields::whole(3, 0, 1, 0, 0, 0),
            Self::Reef => Yields::whole(1, 1, 0, 0, 0, 0),
            Self::VolcanicSoil => Yields::whole(1, 1, 0, 0, 0, 0),
            Self::None | Self::Ice | Self::Lake | Self::Volcano => Yields::ZERO,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResourceClass {
    Bonus = 0,
    Luxury = 1,
    Strategic = 2,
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
}

impl GovernorKind {
    pub const COUNT: usize = 7;
    pub const ALL: [Self; 7] = [
        Self::Magnus,
        Self::Pingala,
        Self::Victor,
        Self::Liang,
        Self::Amani,
        Self::Moksha,
        Self::Reyna,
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
}

impl GreatPersonClass {
    pub const COUNT: usize = 9;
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
    pub unique: bool,
    pub untrainable: bool,
    pub faith_purchase: bool,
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
    pub ignores_zoc: bool,
    pub can_found_city: bool,
    pub can_improve: bool,
    pub can_capture_cities: bool,
    pub capturable_civilian: bool,
    pub free_disembark: bool,
    /// Ignore the movement surcharge. Combat river penalties and ZoC are independent.
    #[serde(default)]
    pub ignores_rivers: bool,
    pub ignores_hills: bool,
    pub ignores_woods: bool,
    pub can_attack_after_moving: bool,
    pub can_enter_ocean: bool,
    pub is_trader: bool,
    #[serde(default)]
    pub can_transfer_to_city: bool,
    #[serde(default)]
    pub protects_traders: bool,
    pub can_spread_religion: bool,
    pub launch_inquisition: bool,
    pub requires_inquisition: bool,
    pub theological_attack: bool,
    pub can_found_religion: bool,
    pub general_aura: bool,
    pub ignores_closed_borders: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitDef {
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
    pub range: u8,
    /// Production cost in whole hammers (stored *100 in economy calculations).
    pub cost: i32,
    /// Faith purchase cost in whole faith (`0` if not faith-purchasable).
    pub faith_cost: i32,
    /// Additional production cost per previously trained/purchased copy (e.g. +30 Settler, +4 Builder).
    pub cost_progression: i32,
    /// Population consumed on completion (`1` for Settler, requires pop >= 2).
    pub population_cost: u8,
    /// Gold maintenance per turn (whole gold).
    pub maintenance: i32,
    /// Build/spread charges (`0` for normal combat units).
    pub charges: u8,
    pub religion_evict_percent: u8,
    pub faith_building: Option<BuildingKind>,
    pub prereq_tech: Option<TechKind>,
    pub prereq_civic: Option<CivicKind>,
    pub prereq_resource: Option<ResourceKind>,
    pub resource_cost: u16,
    pub resource_upkeep: u8,
    pub obsolete_tech: Option<TechKind>,
    pub upgrade_to: Option<UnitKind>,
    pub flags: UnitFlags,
    pub modifiers: Vec<ModifierDef>,
}

impl UnitDef {
    // The five primary formation slots share one combat layer. The three
    // other layers each have their own civilian slot.
    pub const PRIMARY: u8 = 0b0001_1111;
    pub const RELIGIOUS: u8 = 1 << 7;

    #[inline]
    pub fn stack_bit(&self) -> u8 {
        if self.flags.is_trader {
            1 << 5
        } else if self.flags.spy {
            1 << 6
        } else if self.class == UnitClass::Religious {
            Self::RELIGIOUS
        } else {
            1 << self.formation as u8
        }
    }

    #[inline]
    pub fn layer_mask(&self) -> u8 {
        let bit = self.stack_bit();
        if bit & Self::PRIMARY != 0 {
            Self::PRIMARY
        } else {
            bit
        }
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
            AttackMode::Melee => self.melee > 0 && self.ranged == 0 && self.bombard == 0,
            AttackMode::Ranged => self.ranged > 0 && self.range > 0,
            AttackMode::Bombard => self.bombard > 0 && self.range > 0,
            AttackMode::Theological => self.flags.theological_attack,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DistrictRole {
    General,
    Center,
    Campus,
    HolySite,
    CommercialHub,
    Harbor,
    IndustrialZone,
    TheaterSquare,
    Encampment,
    Aerodrome,
    Canal,
    Dam,
    Aqueduct,
    Government,
    Spaceport,
    Neighborhood,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictCost {
    #[default]
    Fixed,
    Progress,
    /// Discount percentage applied to base cost before game progress.
    UnderAverage(u8),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DistrictDef {
    pub venue: Option<crate::Venue>,
    #[serde(default)]
    pub hills: Option<bool>,
    #[serde(default)]
    pub requires_forest: bool,
    #[serde(default)]
    pub exclusive_with: Option<DistrictKind>,
    #[serde(default)]
    pub replaces: Option<DistrictKind>,
    #[serde(default)]
    pub removed_on_capture: bool,
    #[serde(default)]
    pub repeatable: bool,
    #[serde(default)]
    pub pricing: DistrictCost,
    pub internal_only: bool,
    pub unique: bool,
    pub role: DistrictRole,
    pub plunder: PlunderKind,
    pub plunder_amount: u16,
    pub kind: DistrictKind,
    pub key: String,
    pub name: String,
    pub specialty: bool,
    pub defensible: bool,
    #[serde(default)]
    pub free_embark: bool,
    pub coastal_only: bool,
    pub cost: i32,
    pub maintenance: i32,
    pub housing: i32,
    pub citizen_slots: u8,
    pub citizen_yields: Yields,
    /// Yields granted to an incoming domestic Trade Route.
    pub trade_domestic_yields: Yields,
    /// Yields granted to an incoming international Trade Route.
    pub trade_intl_yields: Yields,
    /// Great Person class points generated per turn (`None` for non-GP districts).
    pub gp_class: Option<GreatPersonClass>,
    pub prereq_tech: Option<TechKind>,
    pub prereq_civic: Option<CivicKind>,
    pub modifiers: Vec<ModifierDef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerPlant {
    pub fuel: ResourceKind,
    pub output_per_fuel: u16,
    pub range: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingDef {
    pub concert_tourism: i32,
    #[serde(default)]
    pub replaces: Option<BuildingKind>,
    pub work_slots: u8,
    pub work_type: Option<WorkKind>,
    pub person_points: Vec<(GreatPersonClass, u8)>,
    pub air_slots: u8,
    pub government_tier: u8,
    pub unique: bool,
    pub worship: bool,
    pub alternative_prereqs: Vec<BuildingKind>,
    pub excludes: Vec<BuildingKind>,
    pub power_demand: u16,
    pub plant: Option<PowerPlant>,
    pub grants_trade_route: bool,
    pub tourism: i32,
    pub palace: bool,
    pub kind: BuildingKind,
    pub key: String,
    pub name: String,
    pub district: DistrictKind,
    pub prereq_building: Option<BuildingKind>,
    pub prereq_tech: Option<TechKind>,
    pub prereq_civic: Option<CivicKind>,
    pub cost: i32,
    pub maintenance: i32,
    pub yields: Yields,
    pub housing: i32,
    pub amenities: i32,
    pub defense: i32,
    pub outer_defense_hp: i32,
    pub modifiers: Vec<ModifierDef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImprovementDef {
    pub seaside_resort: bool,
    pub engineer_only: bool,
    pub silo: bool,
    pub tile_zoc: bool,
    pub adjacent_zoc: bool,
    pub tunnel: bool,
    pub requires_resource: bool,
    pub mine: bool,
    pub kind: ImprovementKind,
    pub key: String,
    pub name: String,
    pub prereq_tech: Option<TechKind>,
    pub prereq_civic: Option<CivicKind>,
    pub yields: Yields,
    /// Housing in hundredths (`50` == +0.5 housing).
    pub housing_hundredths: i32,
    pub defense_bonus: i32,
    pub plunder: PlunderKind,
    pub plunder_amount: u16,
    pub requires_hills: bool,
    pub water_only: bool,
    pub allowed_terrains: u8, // bitmask of Terrain
    pub modifiers: Vec<ModifierDef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarvestDef {
    pub tech: TechKind,
    pub yields: Yields,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceDef {
    pub extraction: i32,
    pub harvest: Option<HarvestDef>,
    pub kind: ResourceKind,
    pub key: String,
    pub name: String,
    pub class: ResourceClass,
    pub reveal_tech: Option<TechKind>,
    pub improvement: ImprovementKind,
    pub yields: Yields,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TechDef {
    pub kind: TechKind,
    pub key: String,
    pub name: String,
    pub era: Era,
    pub cost: i32,
    pub prereqs: BitMask128,
    pub repeatable: bool,
    #[serde(default)]
    pub barbarian_free: bool,
    pub allows_embark: bool,
    #[serde(default)]
    pub boosts_embarked_movement: bool,
    pub allows_ocean: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CivicDef {
    pub kind: CivicKind,
    pub key: String,
    pub name: String,
    pub era: Era,
    pub cost: i32,
    pub prereqs: BitMask128,
    pub repeatable: bool,
    #[serde(default)]
    pub barbarian_free: bool,
    pub grants_spy: bool,
    pub unlocks_flanking: bool,
    pub unlocks_formation: Option<MilitaryFormation>,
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
    pub const LASER_ALUMINUM: i32 = 30;
    pub const LASER_POWER: u16 = 5;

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

/// The complete immutable ruleset. All tables are dense `Vec`s indexed by `*Kind::index()`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ruleset {
    #[serde(default)]
    pub camp_inspiration: Option<CivicKind>,
    #[serde(default)]
    pub leaders: Vec<crate::LeaderDef>,
    #[serde(default)]
    pub natural_wonders: Vec<NaturalWonderDef>,
    #[serde(default)]
    pub global_modifiers: Vec<ModifierDef>,
    pub feature_removal: Vec<(Feature, HarvestDef)>,
    pub name: String,
    pub boost_percent: i32,
    pub units: Vec<UnitDef>,
    pub districts: Vec<DistrictDef>,
    pub buildings: Vec<BuildingDef>,
    pub improvements: Vec<ImprovementDef>,
    pub resources: Vec<ResourceDef>,
    pub techs: Vec<TechDef>,
    pub civics: Vec<CivicDef>,
    pub policies: Vec<PolicyDef>,
    pub governments: Vec<GovernmentDef>,
    pub wonders: Vec<WonderDef>,
    pub promotions: Vec<PromotionDef>,
    pub projects: Vec<ProjectDef>,
    pub beliefs: Vec<BeliefDef>,
}

impl Ruleset {
    #[inline]
    pub fn unit(&self, kind: UnitKind) -> &UnitDef {
        &self.units[kind.index()]
    }

    #[inline]
    pub fn district(&self, kind: DistrictKind) -> &DistrictDef {
        &self.districts[kind.index()]
    }

    #[inline]
    pub fn building(&self, kind: BuildingKind) -> &BuildingDef {
        &self.buildings[kind.index()]
    }

    #[inline]
    pub fn improvement(&self, kind: ImprovementKind) -> &ImprovementDef {
        &self.improvements[kind.index()]
    }

    #[inline]
    pub fn resource(&self, kind: ResourceKind) -> &ResourceDef {
        &self.resources[kind.index()]
    }

    #[inline]
    pub fn tech(&self, kind: TechKind) -> &TechDef {
        &self.techs[kind.index()]
    }

    #[inline]
    pub fn civic(&self, kind: CivicKind) -> &CivicDef {
        &self.civics[kind.index()]
    }

    #[inline]
    pub fn policy(&self, kind: PolicyKind) -> &PolicyDef {
        &self.policies[kind.index()]
    }

    #[inline]
    pub fn government(&self, kind: GovernmentKind) -> &GovernmentDef {
        &self.governments[kind.index()]
    }

    #[inline]
    pub fn wonder(&self, kind: WonderKind) -> &WonderDef {
        &self.wonders[kind.index()]
    }

    #[inline]
    pub fn promotion(&self, kind: PromotionKind) -> &PromotionDef {
        &self.promotions[kind.index()]
    }

    #[inline]
    pub fn project(&self, kind: ProjectKind) -> &ProjectDef {
        &self.projects[kind.index()]
    }

    #[inline]
    pub fn belief(&self, id: c6_core::BeliefId) -> &BeliefDef {
        &self.beliefs[id.index()]
    }
}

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
}

impl WorkKind {
    pub fn yield_and_tourism(self) -> (Yields, i32) {
        match self {
            Self::Writing => (Yields::whole(0, 0, 0, 0, 2, 0), 2),
            Self::Art => (Yields::whole(0, 0, 0, 0, 3, 0), 2),
            Self::Music => (Yields::whole(0, 0, 0, 0, 4, 0), 4),
            Self::Relic => (Yields::whole(0, 0, 0, 0, 0, 4), 8),
            Self::Artifact => (Yields::whole(0, 0, 0, 0, 3, 0), 3),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NaturalWonderDef {
    pub name: String,
    pub volcano: bool,
    pub adjacent: Yields,
}
