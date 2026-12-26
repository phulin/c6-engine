//! Authoritative domain entities (Player, City, District, Unit, TradeRoute, Camp).
//! Flat, compact, zero `BTreeMap`s or `#[serde(skip)]` fields.

use crate::board::RememberedPlot;
use c6_core::{
    BeliefId, BitMask64, BitMask128, BitSet, BuildingKind, CityId, CivicKind, DistrictId,
    DistrictKind, GovernmentKind, MovementPoints, PlayerId, PlotId, PolicyKind, ProjectKind,
    ReligionId, ResourceKind, TechKind, UnitId, UnitKind, WonderKind,
};
use c6_rules::{Era, GovernorKind, GreatPersonClass};
use serde::{Deserialize, Serialize};

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlayerKind {
    #[default]
    Major = 0,
    CityState = 1,
    Barbarian = 2,
    FreeCities = 3,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Decisions = 0,
    Finished = 1,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VictoryKind {
    Domination = 0,
    Science = 1,
    Culture = 2,
    Religion = 3,
    Diplomacy = 4,
    Score = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Victory {
    pub winner: PlayerId,
    pub kind: VictoryKind,
    pub turn: u32,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CitizenFocus {
    #[default]
    Balanced = 0,
    Food = 1,
    Production = 2,
    Gold = 3,
    Science = 4,
    Culture = 5,
    Faith = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProductionItem {
    RepairDistrict(DistrictId),
    RepairBuilding(BuildingKind),
    Unit(UnitKind),
    Building(BuildingKind),
    District { kind: DistrictKind, plot: PlotId },
    Wonder { kind: WonderKind, plot: PlotId },
    Project(ProjectKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionOrder {
    pub item: ProductionItem,
    /// Production invested in hundredths (`1.00 hammer == 100`).
    pub progress: i32,
    /// Remainder in 1/64 of a hundredth. A Q8 tick is exactly 25 such units.
    #[serde(default)]
    pub fraction: u8,
    /// Cost in hundredths. Scaling costs refresh when credited.
    pub cost: i32,
}

impl ProductionOrder {
    pub fn has_progress(&self) -> bool {
        self.progress != 0 || self.fraction != 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StandingOrder {
    #[default]
    None,
    Skip,
    Sleep,
    Fortify,
    FortifyUntilHealed,
    MoveTo {
        destination: PlotId,
        allow_attack: bool,
    },
    AutomateExploration,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgeProgress {
    pub age: c6_rules::Age,
    pub era_score: u32,
    pub era_start_score: u32,
    /// Historic moments survive the destruction of the park and its city.
    pub has_created_park: bool,
    pub age_threshold_adjustment: i16,
    pub dedications: BitMask64,
    pub dedication_choices: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Arsenal {
    pub weapon_programs: [bool; 2],
    pub weapons: [u16; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpaceProgress {
    pub space_stage: u8,
    pub expedition_distance: u16,
    pub lagrange_lasers: u16,
}

/// XP2 recomputes visits from each civilization when the destination
/// applies tourism. Other destinations keep their previous count until then.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TourismFlow {
    pub fraction_q8: u8,
    pub visitors: i32,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TourismProgress {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<crate::works::Band>,
    pub from: Vec<TourismFlow>,
    pub departed: i32,
    pub dominant_over: BitMask64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub kind: PlayerKind,
    /// None for computer-controlled seats, including default self-play.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_difficulty: Option<c6_rules::Difficulty>,
    pub alive: bool,
    pub capital: CityId,
    pub original_capital: CityId,
    #[serde(default)]
    pub home_continent: Option<u8>,
    /// Gold treasury in hundredths (`1.00 gold == 100`).
    pub gold: i64,
    #[serde(default)]
    pub bankruptcy_amenities: u16,
    #[serde(flatten)]
    pub arsenal: Arsenal,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spies: Vec<Option<crate::espionage::Spy>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub promotion_history: Vec<(c6_core::PromotionKind, u32)>,
    /// Faith balance in hundredths.
    pub faith: i64,
    pub era: Era,
    #[serde(flatten)]
    pub ages: AgeProgress,
    pub government: GovernmentKind,
    #[serde(default)]
    pub government_legacies: BitMask64,
    #[serde(default)]
    pub diplomatic_favor: i32,
    pub active_policies: Vec<PolicyKind>,
    pub policy_unlocked_this_turn: bool,
    pub techs: BitMask128,
    pub tech_boosts: BitMask128,
    pub current_tech: Option<TechKind>,
    pub tech_progress: Vec<i32>,
    pub science_overflow: i32,
    pub civics: BitMask128,
    pub civic_boosts: BitMask128,
    pub current_civic: Option<CivicKind>,
    pub civic_progress: Vec<i32>,
    pub culture_overflow: i32,
    #[serde(default)]
    pub leader: Option<c6_rules::Leader>,
    #[serde(default)]
    pub unique_units: BitMask128,
    #[serde(default)]
    pub unique_districts: BitMask64,
    /// Eligibility at the last pricing event. Completing one type need
    /// not change the quoted price of a different type until research.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub district_discounts: Option<BitMask64>,
    #[serde(default)]
    pub unique_buildings: BitMask128,
    pub unit_counts: Vec<u16>,
    pub strategic_stock: Vec<i32>,
    #[serde(default)]
    pub shortages: BitMask64,
    pub highest_melee_strength: i16,
    pub highest_ranged_strength: i16,
    pub envoys_available: u16,
    pub influence_points: i32,
    #[serde(flatten)]
    pub space: SpaceProgress,
    pub diplomatic_victory_points: u16,
    /// Pantheon belief claimed by this player (if any).
    pub pantheon: Option<BeliefId>,
    /// Founded religion ID (if any).
    pub religion: Option<ReligionId>,
    /// Lifetime accumulated Culture in hundredths (for Domestic Tourists).
    pub lifetime_culture: i64,
    /// Cumulative Tourism sent to each player slot (for Foreign Tourists).
    pub cumulative_tourism: Vec<i64>,
    #[serde(default)]
    pub tourism: TourismProgress,
    /// Great Person points accrued per class (hundredths).
    #[serde(deserialize_with = "crate::works::points")]
    pub gp_points: [i32; GreatPersonClass::COUNT],
    /// Available Governor Titles and fixed-size assignment table (`CityId::NONE` = unassigned).
    pub governor_titles: u8,
    #[serde(default)]
    pub governors: crate::governors::Governors,
    #[serde(default)]
    pub launched_inquisition: bool,
    pub governor_assignments: [CityId; GovernorKind::COUNT],
    /// Base & earned Trade Route capacity.
    pub trade_capacity: u8,
    /// Tracking counters for clean Eureka/Inspiration triggers.
    pub barbarians_killed: u16,
    pub improvements_built: u16,
    pub cities: Vec<CityId>,
    pub units: Vec<UnitId>,
    pub discovered: BitSet,
    pub visible: BitSet,
    /// Plots where a normally concealed unit can be identified.
    #[serde(default)]
    pub detection: BitSet,
    #[serde(with = "crate::sparse")]
    pub remembered: Vec<RememberedPlot>,
    pub score: i32,
}

impl Player {
    pub fn new(
        id: PlayerId,
        name: String,
        kind: PlayerKind,
        plot_count: usize,
        tech_count: usize,
        civic_count: usize,
        unit_count: usize,
        resource_count: usize,
        default_gov: GovernmentKind,
    ) -> Self {
        Self {
            id,
            name,
            kind,
            human_difficulty: None,
            alive: true,
            capital: CityId::NONE,
            original_capital: CityId::NONE,
            home_continent: None,
            gold: 0,
            bankruptcy_amenities: 0,
            arsenal: Arsenal::default(),
            spies: Vec::new(),
            promotion_history: Vec::new(),
            faith: 0,
            era: Era::Ancient,
            ages: AgeProgress::default(),
            government: default_gov,
            government_legacies: BitMask64::EMPTY,
            diplomatic_favor: 0,
            active_policies: Vec::new(),
            policy_unlocked_this_turn: false,
            techs: BitMask128::EMPTY,
            tech_boosts: BitMask128::EMPTY,
            current_tech: None,
            tech_progress: vec![0; tech_count],
            science_overflow: 0,
            civics: BitMask128::EMPTY,
            civic_boosts: BitMask128::EMPTY,
            current_civic: None,
            civic_progress: vec![0; civic_count],
            culture_overflow: 0,
            leader: None,
            unique_units: BitMask128::EMPTY,
            unique_districts: BitMask64::EMPTY,
            district_discounts: None,
            unique_buildings: BitMask128::EMPTY,
            unit_counts: vec![0; unit_count],
            strategic_stock: vec![0; resource_count],
            shortages: BitMask64::EMPTY,
            highest_melee_strength: 10,
            highest_ranged_strength: 0,
            envoys_available: 0,
            influence_points: 0,
            space: SpaceProgress::default(),
            diplomatic_victory_points: 0,
            pantheon: None,
            religion: None,
            lifetime_culture: 0,
            cumulative_tourism: Vec::new(),
            tourism: TourismProgress::default(),
            gp_points: [0; GreatPersonClass::COUNT],
            governor_titles: 0,
            governors: Default::default(),
            launched_inquisition: false,
            governor_assignments: [CityId::NONE; GovernorKind::COUNT],
            trade_capacity: 0,
            barbarians_killed: 0,
            improvements_built: 0,
            cities: Vec::new(),
            units: Vec::new(),
            discovered: BitSet::new(plot_count),
            visible: BitSet::new(plot_count),
            detection: BitSet::new(plot_count),
            remembered: vec![RememberedPlot::default(); plot_count],
            score: 0,
        }
    }

    #[inline]
    pub fn has_tech(&self, tech: TechKind) -> bool {
        self.techs.contains(tech.index())
    }

    #[inline]
    pub fn has_civic(&self, civic: CivicKind) -> bool {
        self.civics.contains(civic.index())
    }

    #[inline]
    pub fn has_policy(&self, policy: PolicyKind) -> bool {
        self.active_policies.contains(&policy)
    }

    #[inline]
    pub fn unit_built_count(&self, kind: UnitKind) -> u16 {
        self.unit_counts.get(kind.index()).copied().unwrap_or(0)
    }

    #[inline]
    pub fn strategic_amount(&self, kind: ResourceKind) -> i32 {
        self.strategic_stock.get(kind.index()).copied().unwrap_or(0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CityIdentity {
    pub fraction_q8: u8,
    pub liberator: Option<PlayerId>,
    /// Major civilizations' cumulative influence during independence.
    pub accumulated: Vec<(PlayerId, i64)>,
    pub rejected: BitMask64,
    /// A cultural accession awaits the recipient's decision.
    pub rebelled_from: Option<PlayerId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct City {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub works: Vec<crate::works::Work>,
    pub id: CityId,
    pub owner: PlayerId,
    pub original_owner: PlayerId,
    /// A chain of wartime captures preserves the last owner before occupation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_before_occupation: Option<PlayerId>,
    #[serde(default)]
    pub occupied: bool,
    pub is_original_capital: bool,
    pub name: String,
    pub plot: PlotId,
    pub population: u16,
    /// Food stored toward next citizen in hundredths.
    pub food_stored: i32,
    /// Culture stored toward next border tile in hundredths.
    pub culture_stored: i32,
    /// Count of tiles expanded via culture (for border expansion curve).
    pub culture_border_count: u16,
    /// Loyalty `0..=100`.
    pub loyalty: i16,
    #[serde(default)]
    pub identity: CityIdentity,
    #[serde(default)]
    pub power_demand: u16,
    #[serde(default)]
    pub power_supplied: u16,
    #[serde(default)]
    pub terrestrial_lasers: u16,
    /// City garrison HP (`0..=200`).
    pub hp: i16,
    pub max_hp: i16,
    /// Outer wall HP (`0` if unwalled).
    pub outer_hp: i16,
    pub outer_max_hp: i16,
    pub ranged_attack_used: bool,
    pub founded_turn: u32,
    pub territory: Vec<PlotId>,
    pub worked_plots: Vec<PlotId>,
    pub districts: Vec<DistrictId>,
    pub buildings: BitMask128,
    pub pillaged_buildings: BitMask128,
    pub queue: Vec<ProductionOrder>,
    /// Off-queue work for items without a physical construction site.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suspended: Vec<ProductionOrder>,
    pub production_overflow: i32,
    #[serde(default)]
    pub overflow_fraction: u8,
    /// Wonder race refunds enter overflow on the next activation.
    #[serde(default)]
    pub production_salvage: i32,
    pub citizen_focus: CitizenFocus,
    /// Luxury amenities distributed to this city during economy reconciliation.
    #[serde(default)]
    pub weariness_amenities: u16,
    pub luxury_amenities: i16,
    /// Players that have established trading posts here.
    #[serde(default)]
    pub trading_posts: BitMask64,
    /// Religious pressure per religion in this city (compact list, typically 0..=3 entries).
    pub religion_pressure: Vec<(ReligionId, i32)>,
}

impl City {
    pub fn loyalty_q8(&self) -> i32 {
        i32::from(self.loyalty) * 256 + i32::from(self.identity.fraction_q8)
    }

    pub fn set_loyalty_q8(&mut self, value: i32) {
        let value = value.clamp(0, 100 * 256);
        self.loyalty = (value / 256) as i16;
        self.identity.fraction_q8 = (value % 256) as u8;
    }

    /// Estimate followers by the religion's share of accumulated pressure.
    pub fn followers(&self, religion: ReligionId) -> u16 {
        let total: i64 = self
            .religion_pressure
            .iter()
            .map(|&(_, v)| i64::from(v))
            .sum();
        if total < 100 {
            return 0;
        }
        let pressure = self
            .religion_pressure
            .iter()
            .find(|&&(r, _)| r == religion)
            .map_or(0, |&(_, v)| i64::from(v));
        ((pressure * i64::from(self.population) + total / 2) / total) as u16
    }

    /// Returns the majority religion if one religion has strictly > 50% of total pressure (min 100).
    pub fn majority_religion(&self) -> Option<ReligionId> {
        let total: i64 = self
            .religion_pressure
            .iter()
            .map(|&(_, v)| i64::from(v))
            .sum();
        if total < 100 {
            return None;
        }
        self.religion_pressure
            .iter()
            .copied()
            .find(|&(_, v)| i64::from(v) * 2 > total)
            .map(|(r, _)| r)
    }

    pub fn add_religion_pressure(&mut self, religion: ReligionId, amount: i32) {
        if amount <= 0 {
            return;
        }
        if let Some(entry) = self
            .religion_pressure
            .iter_mut()
            .find(|(r, _)| *r == religion)
        {
            entry.1 = entry.1.saturating_add(amount);
        } else {
            self.religion_pressure.push((religion, amount));
        }
    }
    #[inline]
    pub fn has_building(&self, kind: BuildingKind) -> bool {
        self.buildings.contains(kind.index())
    }

    #[inline]
    pub fn has_operating_building(&self, kind: BuildingKind) -> bool {
        self.buildings.contains(kind.index()) && !self.pillaged_buildings.contains(kind.index())
    }

    #[inline]
    pub fn active_order(&self) -> Option<&ProductionOrder> {
        self.queue.first()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct District {
    /// Construction association for the wonder footprint and any free Canal extensions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wonder: Option<WonderKind>,
    /// Whole production fixed at placement, including for later repairs.
    #[serde(default)]
    pub construction_cost: i32,
    /// Invested production in hundredths while the site is off the queue.
    #[serde(default)]
    pub suspended_progress: i32,
    #[serde(default)]
    pub suspended_fraction: u8,
    #[serde(default)]
    pub last_strike_turn: Option<u32>,
    pub id: DistrictId,
    pub city: CityId,
    pub kind: DistrictKind,
    pub plot: PlotId,
    pub completed: bool,
    pub pillaged: bool,
    pub hp: i16,
    pub max_hp: i16,
    pub outer_hp: i16,
    pub outer_max_hp: i16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tribe: Option<c6_core::TribeId>,
    pub id: UnitId,
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub plot: PlotId,
    pub hp: i16,
    pub movement: MovementPoints,
    pub movement_start: MovementPoints,
    /// Extra cost paid when leaving a domain transition tile this turn.
    #[serde(default, skip_serializing_if = "zero_movement")]
    pub exit_cost: MovementPoints,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escort: Option<UnitId>,
    pub has_moved: bool,
    pub attacks_remaining: u8,
    pub charges: u8,
    pub xp: u16,
    pub level: u8,
    pub promotions: c6_core::BitMask192,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promotion_choices: Option<[c6_core::PromotionKind; 3]>,
    #[serde(default)]
    pub formation: c6_rules::MilitaryFormation,
    pub fortified_turns: u8,
    pub embarked: bool,
    pub standing_order: StandingOrder,
    pub acted_this_turn: bool,
    /// Religion carried by religious units (Missionary/Apostle).
    pub religion: Option<ReligionId>,
}

fn zero_movement(mp: &MovementPoints) -> bool {
    mp.is_zero()
}

impl Unit {
    pub const MAX_HP: i16 = 100;

    #[inline]
    pub fn has_promotion(&self, kind: c6_core::PromotionKind) -> bool {
        self.promotions.contains(kind.index())
    }

    #[inline]
    pub fn xp_for_next_level(&self) -> u16 {
        // Civ VI standard promotion thresholds: 15, 45, 90, 150, ... (15 * n*(n+1)/2)
        let next = self.level as u16 + 1;
        15u16.saturating_mul(next).saturating_mul(next + 1) / 2
    }

    #[inline]
    pub fn can_promote(&self) -> bool {
        self.xp >= self.xp_for_next_level()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeRoute {
    /// Outbound itinerary including both cities. The return leg walks it backwards.
    #[serde(default)]
    pub path: Vec<PlotId>,
    #[serde(default)]
    pub started_turn: u32,
    pub owner: PlayerId,
    pub origin: CityId,
    pub destination: CityId,
    pub turns_remaining: u16,
    pub trader_unit: UnitId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Religion {
    pub id: ReligionId,
    pub founder: PlayerId,
    pub holy_city: CityId,
    pub founder_belief: BeliefId,
    pub follower_belief: BeliefId,
    #[serde(default)]
    pub worship: Option<BeliefId>,
    #[serde(default)]
    pub enhancer: Option<BeliefId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarbarianCamp {
    pub plot: PlotId,
    pub spawned_turn: u32,
    #[serde(default)]
    pub tribe: Option<c6_core::TribeId>,
}
