//! Authoritative domain entities (Player, City, District, Unit, TradeRoute, Camp).
//! Flat, compact, zero `BTreeMap`s or `#[serde(skip)]` fields.

mod growth;
pub use growth::{CitizenFocus, FocusDirective, FocusYield};

use crate::state::board::RememberedPlot;
use c6_core::{
    BeliefId, BitMask64, BitMask128, BitMask192, BitSet, BuildingKind, CityId, CivicKind,
    DistrictId, DistrictKind, GovernmentKind, PlayerId, PlotId, PolicyKind, ProjectKind,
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
    /// The outgoing player has finished. The selected player has yet to collect income.
    Starting = 2,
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
    /// XP2's default victory, available only when conquest is disabled.
    LastStanding = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Victory {
    pub winner: PlayerId,
    pub kind: VictoryKind,
    pub turn: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProductionItem {
    RepairDistrict(DistrictId),
    RepairBuilding(BuildingKind),
    Unit(UnitKind),
    Building(BuildingKind),
    District {
        kind: DistrictKind,
        plot: PlotId,
    },
    Wonder {
        kind: WonderKind,
        plot: PlotId,
    },
    Project(ProjectKind),
    Formation {
        kind: UnitKind,
        rank: c6_rules::MilitaryFormation,
    },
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
    /// XP2 only exempts positive investment from strategic start costs.
    pub fn has_progress(&self) -> bool {
        self.progress > 0 || (self.progress == 0 && self.fraction != 0)
    }

    /// An automatic upgrade can leave a negative unit balance. Keep it
    /// through queue changes even though it grants no investment exemption.
    pub fn has_balance(&self) -> bool {
        self.progress != 0 || self.fraction != 0
    }
}

pub use crate::state::orders::UnitOrders;

pub use crate::state::era_scores::AgeProgress;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Arsenal {
    pub weapon_programs: [bool; 2],
    pub weapons: [u16; 2],
    /// Foreign, non-team city centers inside successful detonations.
    pub city_hits: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpaceProgress {
    pub space_stage: u8,
    pub expedition_distance: u16,
    /// Lifetime orbital projects advanced, including lost launch cities.
    pub lagrange_lasers: u16,
}

pub use crate::state::works::{TourismFlow, TourismLocation, TourismProgress};

/// Successful village and meteor draws, independent of rewards that could be applied.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VillageHistory([u32; c6_rules::villages::Category::COUNT]);

impl VillageHistory {
    pub fn count(&self, category: c6_rules::villages::Category) -> u32 {
        self.0[category as usize]
    }

    pub fn record(&mut self, category: c6_rules::villages::Category) {
        self.0[category as usize] = self.count(category).saturating_add(1);
    }
}

/// Both Nalanda modifiers are permanent. Gaining suzerainty attaches
/// the reward even if the first qualifying improvement comes later.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NalandaReward {
    #[default]
    Unavailable,
    Attached,
    Granted,
}

/// Non-stockpiled resources at the last luxury distribution. A change in
/// copies, even for an ordinary bonus resource, triggers a new distribution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllocationResource {
    pub kind: ResourceKind,
    pub owned: i32,
    pub exported: i32,
    pub imported: i32,
    pub extra: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerFacts {
    pub capital: CityId,
    pub era: Era,
    pub ages: AgeProgress,
    /// NONE during anarchy or when setup provides no starting government.
    pub government: GovernmentKind,
    /// Occupied slots, including cards returned by BuildSlots.
    pub active_policies: Vec<PolicyKind>,
    /// Restored without a PolicyEnacted signal. These occupy slots but
    /// have no attached effects until explicitly slotted again.
    pub(in crate::state) restored_policies: Vec<PolicyKind>,
    pub(crate) rejected_policies: BitMask192,
    pub techs: BitMask128,
    pub civics: BitMask128,
    #[serde(default)]
    pub leader: Option<c6_rules::Leader>,
    /// Signed total at this player's last Congress activation.
    /// Pantheon belief claimed by this player (if any).
    pub pantheon: Option<BeliefId>,
    /// Founded religion ID (if any).
    pub religion: Option<ReligionId>,
    pub gp_bonuses: BitMask64,
    #[serde(default)]
    pub governors: crate::state::governors::Governors,
    pub governor_assignments: [CityId; GovernorKind::COUNT],
}
impl std::ops::Deref for Player {
    type Target = PlayerFacts;
    fn deref(&self) -> &PlayerFacts {
        &self.facts
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub(in crate::state) facts: PlayerFacts,
    #[serde(default)]
    pub village_history: VillageHistory,
    /// Sources still granting Great Person effects to newly founded cities.
    #[serde(default)]
    pub city_legacy_sources: Vec<(c6_rules::great_people::actions::Legacy, DistrictId)>,
    pub post_boosts: BitMask64,
    /// Original construction events, including wonders and transient project buildings.
    pub buildings_constructed: u32,
    /// Original wonder completions by this player, retained after capture or destruction.
    pub wonders_constructed: u32,
    /// Lifetime specialty completions, including sites recreated on city transfer.
    pub specialty_districts_constructed: u32,
    pub(in crate::state) project_counts: Vec<u32>,
    pub id: PlayerId,
    pub team: c6_core::TeamId,
    pub name: String,
    pub kind: PlayerKind,
    /// None for computer-controlled seats, including default self-play.
    #[serde(default)]
    pub human_difficulty: Option<c6_rules::Difficulty>,
    #[serde(default)]
    pub(in crate::state) computer_difficulty: Option<c6_rules::Difficulty>,
    #[serde(default)]
    pub founding_grants: c6_rules::FoundingGrants,
    pub alive: bool,
    /// Last attack-capable mover if it entered an owned center. The
    /// garrison requirement gives that unit priority until the next move.
    pub center_arrival: UnitId,
    /// A change of unit owner does not signal a move for the previous owner.
    pub(crate) retained_garrisons: Vec<CityId>,
    pub start_plot: Option<PlotId>,
    pub original_capital: CityId,
    #[serde(default)]
    pub home_continent: Option<u8>,
    /// First acquisition includes conquered cities. Losing them does not reopen a founding reward.
    pub settled_continents: Vec<u8>,
    /// Gold treasury in hundredths (`1.00 gold == 100`).
    pub gold: i64,
    pub treasury_income: crate::state::income::TreasuryIncome,
    /// Remainders below the displayed hundredths, in 1/6400 units.
    pub income_fractions: crate::state::income::Fractions,
    #[serde(default)]
    pub bankruptcy_amenities: u16,
    pub arsenal: Arsenal,
    #[serde(default)]
    pub espionage: crate::state::espionage::Espionage,
    #[serde(default)]
    pub promotion_history: Vec<(c6_core::PromotionKind, u32)>,
    /// Faith balance in hundredths.
    pub faith: i64,
    pub governments_used: BitMask64,
    pub government_changed_on: Option<u32>,
    pub government_review: crate::state::GovernmentReview,
    /// Last selection for each nonzero tier, including a pending restoration.
    pub last_governments: [GovernmentKind; 4],
    pub anarchy: Option<Anarchy>,
    #[serde(default)]
    pub government_legacies: BitMask64,
    #[serde(default)]
    pub revived_players: BitMask64,
    #[serde(default)]
    pub territorial_war_turn: Option<u32>,
    #[serde(default)]
    pub liberation_war_turn: Option<u32>,
    /// Major-to-major declarations only. Defensive participation doesn't add to these totals.
    pub wars_declared: u32,
    pub surprise_wars_declared: u32,
    pub war_initiated_turn: u32,
    pub surprise_war_turn: Option<u32>,
    pub war_received_turn: Option<u32>,
    pub city_liberated_turn: Option<u32>,
    pub city_captured_turn: Option<u32>,
    #[serde(default)]
    pub diplomatic_favor: i32,
    /// Congress credits, including refunds and other gains spent in the same turn.
    pub lifetime_favor_received: i32,
    /// Stats adds only positive changes between successive activations.
    pub lifetime_favor_gained: i32,
    pub favor_at_activation: i32,
    pub new_favor: i32,
    /// Includes targetless scored competitions, counted on activation.
    pub emergencies_joined: u32,
    /// Cities gained less cities lost by cultural identity.
    pub net_loyalty_transfers: i32,
    pub competition_rewards: crate::state::congress::CompetitionRewards,
    pub(in crate::state) enacted_policies: BitMask192,
    /// SetModifiedPolicySlot appends each grant before Congress and replacements.
    pub(in crate::state) additional_policy_slots: Vec<c6_rules::PolicySlotKind>,
    /// CityHasHighAdjacencyDistrict samples only on attachment and district events.
    pub(in crate::state) policy_adjacencies: Vec<(CityId, PolicyKind, i32)>,
    /// CityHasDistrict attachments surviving silent damage during acquisition.
    pub(in crate::state) transferred_bonuses: Vec<(CityId, c6_rules::CityState)>,
    pub(in crate::state) transferred_specialties: Vec<(CityId, c6_rules::ModifierSource, u8)>,
    pub(in crate::state) policy_positions: Vec<crate::state::PolicyPosition>,
    pub policy_unlocked_this_turn: bool,
    pub last_policy_change: Option<u32>,
    pub tech_boosts: BitMask128,
    pub nalanda_reward: NalandaReward,
    /// Discoveries that trigger Upgrade Units, excluding initial grants.
    pub research_gains: u64,
    pub research_ballot: Option<Box<crate::state::research::Ballot>>,
    pub repeated_techs: u32,
    pub repeated_civics: u32,
    pub current_tech: Option<TechKind>,
    pub(in crate::state) queued_techs: Vec<TechKind>,
    pub tech_progress: Vec<i32>,
    pub science_overflow: i32,
    pub civic_boosts: BitMask128,
    pub current_civic: Option<CivicKind>,
    pub(in crate::state) queued_civics: Vec<CivicKind>,
    pub civic_progress: Vec<i32>,
    pub culture_overflow: i32,
    pub opening_agenda: Option<c6_rules::RandomAgenda>,
    pub civic_agenda: Option<c6_rules::RandomAgenda>,
    pub city_state: Option<c6_rules::CityState>,
    /// Retired tribe that became this city-state, if founded by clan conversion.
    pub clan_origin: Option<c6_core::TribeId>,
    #[serde(default)]
    pub unique_units: BitMask192,
    #[serde(default)]
    pub unique_districts: BitMask64,
    /// Eligibility at the last pricing event. Completing one type need
    /// not change the quoted price of a different type until research.
    #[serde(default)]
    pub district_discounts: Option<BitMask64>,
    #[serde(default)]
    pub unique_buildings: BitMask128,
    pub unit_counts: Vec<u16>,
    /// Q8 remainder after retracting production bonuses, by unit type.
    pub(in crate::state) unit_production_rounding: Vec<(UnitKind, i32)>,
    pub strategic_stock: Vec<i32>,
    /// Local improvements seen by Hattusa on the last change to each resource.
    #[serde(default)]
    pub(crate) hattusa_improved: BitMask64,
    /// Owned resource deductions shared by all production queues. A
    /// resumed project or interrupted non-major can leave lasting holds.
    pub strategic_reservations: Vec<(ResourceKind, i32)>,
    pub(crate) extracted_resources: Vec<(ResourceKind, i32)>,
    pub(crate) unit_demand: Vec<(ResourceKind, i32)>,
    /// Resources actually converted by power plants on the last activation.
    pub power_fuel: Vec<(ResourceKind, i32)>,
    #[serde(default)]
    pub shortages: BitMask64,
    /// HP-weighted forces on the most recent Stats activation.
    /// The combined score includes gold and rounds down only after
    /// adding all domains and the treasury share.
    pub military_strength: i32,
    pub air_military_strength: i32,
    pub naval_military_strength: i32,
    pub land_military_strength: i32,
    /// City production, faith, science and culture at Stats activation, before city turns.
    pub agenda_yields_q8: [i64; 4],
    /// Stats activation across all domains, net of the integer gold contribution.
    pub military_strength_without_gold: i32,
    pub highest_melee_strength: i16,
    pub highest_ranged_strength: i16,
    pub highest_bombard_strength: i16,
    /// Cumulative whole Gold paid to levy city-state forces, after discounts.
    pub gold_spent_levying: i32,
    pub envoys_available: u16,
    /// Influence review persists until a new token or a new eligible contact.
    pub envoys_considered: bool,
    pub influence_points: i32,
    pub space: SpaceProgress,
    /// Signed XP2 player stat. A negative Congress resolution can leave a deficit.
    pub diplomatic_victory_points: i32,
    pub religion_progress: crate::state::ReligionProgress,
    /// Lifetime accumulated Culture in hundredths (for Domestic Tourists).
    pub lifetime_culture: i64,
    /// Cumulative Tourism sent to each player slot (for Foreign Tourists).
    pub cumulative_tourism: Vec<i64>,
    #[serde(default)]
    pub tourism: TourismProgress,
    /// Ordered XP2 distribution at the last resource signal. Population and
    /// local amenities can change before the next allocation.
    pub luxury_allocations: Vec<(CityId, ResourceKind)>,
    pub allocation_resources: Vec<AllocationResource>,
    pub free_luxuries: Vec<(c6_core::ResourceKind, u8)>,
    pub revealed_resources: BitMask64,
    /// Great Person points accrued per class (hundredths).
    #[serde(deserialize_with = "crate::state::works::points")]
    pub gp_points: [i32; GreatPersonClass::COUNT],
    /// Per-turn and project earnings since the last religion settlement.
    pub gp_earned: [i32; GreatPersonClass::COUNT],
    pub gp_fractions: crate::state::great_people::Fractions,
    /// Available Governor Titles and fixed-size assignment table (`CityId::NONE` = unassigned).
    pub governor_titles: u8,
    #[serde(default)]
    pub launched_inquisition: bool,
    /// Base & earned Trade Route capacity.
    pub trade_capacity: u8,
    /// Remembered trading posts, including posts completed out of sight.
    /// Validate against the last survey, never a hidden city's live state.
    pub trading_post_reports: Vec<(CityId, PlotId)>,
    /// Build queue unit completions in dispatch order for this activation.
    pub training_reports: Vec<(CityId, UnitKind, UnitId)>,
    /// XP2 records every invested wonder loss, including repeat sites.
    pub wonders_lost_plots: Vec<PlotId>,
    pub barbarians_killed: u16,
    pub improvements_built: u16,
    pub cities: Vec<CityId>,
    /// Regions that intersect the radius of a city founded by this player.
    #[serde(default)]
    pub primary_regions: Vec<u16>,
    pub(crate) free_city_sightings: Vec<(UnitId, PlotId)>,
    pub(crate) free_city_threats: Vec<UnitId>,
    pub units: Vec<UnitId>,
    pub(in crate::state) instances: crate::state::instances::Instances,
    pub discovered: BitSet,
    pub visible: BitSet,
    /// Terrain mapped without a resource update. A map exchange can give
    /// live sight of these plots without supplying the missing report.
    pub surveyed_without_resources: BitSet,
    /// Plots where a normally concealed unit can be identified.
    #[serde(default)]
    pub detection: BitSet,
    /// Direct detection minus the current footprints. A withdrawal uses the
    /// current terrain and abilities, even if placement used different ones.
    pub direct_detection_offsets: Vec<(PlotId, i32)>,
    /// Live combined detection minus the sum of active direct donors.
    /// A blocker changes ordinary sight alone. Keep these differences
    /// private to the viewer, ordered by plot, across simulation resumes.
    pub detection_offsets: Vec<(PlotId, i32)>,
    #[serde(with = "crate::state::sparse")]
    pub remembered: Vec<RememberedPlot>,
    pub score: i32,
    pub score_turn: Option<u32>,
}

mod sight;
pub use sight::{ResourceKnowledge, ResourceVisibility};

/// Pending government and the former slot assignments used at restoration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anarchy {
    pub government: GovernmentKind,
    pub ends: u32,
    pub previous: Vec<(c6_rules::PolicySlotKind, PolicyKind)>,
}

impl Player {
    #[cfg(test)]
    pub(crate) fn setup_facts(&mut self) -> &mut PlayerFacts {
        &mut self.facts
    }

    /// Free Cities Assault Force requests UNITAI_COMBAT across domains.
    /// Existing assignments are grandfathered when obsolete.
    pub fn can_recruit_assault(&self, d: &c6_rules::UnitDef) -> bool {
        d.is_combat() && d.class != c6_rules::UnitClass::Recon && !self.unit_obsolete(d)
    }
}

impl super::GameState {
    pub(crate) fn new_player(
        &self,
        name: String,
        kind: PlayerKind,
        default_gov: GovernmentKind,
    ) -> Player {
        let rules = self.rules();
        let plot_count = self.board().plot_count();
        Player {
            id: PlayerId::new(self.players().slot_count() as u32),
            facts: PlayerFacts {
                capital: CityId::NONE,
                era: Era::Ancient,
                ages: AgeProgress {
                    // XP2 Ancient start, before the first settlement.
                    era_start_shift: -3,
                    ..AgeProgress::default()
                },
                government: default_gov,
                active_policies: Vec::new(),
                restored_policies: Vec::new(),
                rejected_policies: BitMask192::default(),
                techs: BitMask128::EMPTY,
                civics: BitMask128::EMPTY,
                leader: None,
                pantheon: None,
                religion: None,
                gp_bonuses: BitMask64::EMPTY,
                governors: Default::default(),
                governor_assignments: [CityId::NONE; GovernorKind::COUNT],
            },
            team: c6_core::TeamId::NONE,
            name,
            kind,
            human_difficulty: None,
            computer_difficulty: Default::default(),
            founding_grants: Default::default(),
            alive: true,
            center_arrival: UnitId::NONE,
            retained_garrisons: Vec::new(),
            start_plot: None,
            original_capital: CityId::NONE,
            home_continent: None,
            settled_continents: Vec::new(),
            gold: 0,
            treasury_income: Default::default(),
            income_fractions: crate::state::income::Fractions {
                tech: vec![0; rules.techs.len()],
                civic: vec![0; rules.civics.len()],
                ..Default::default()
            },
            bankruptcy_amenities: 0,
            arsenal: Arsenal::default(),
            espionage: Default::default(),
            promotion_history: Vec::new(),
            village_history: VillageHistory::default(),
            city_legacy_sources: Vec::new(),
            post_boosts: BitMask64::EMPTY,
            buildings_constructed: 0,
            wonders_constructed: 0,
            specialty_districts_constructed: 0,
            project_counts: Vec::new(),
            faith: 0,
            governments_used: if default_gov.is_some() {
                BitMask64::bit(default_gov.index())
            } else {
                BitMask64::EMPTY
            },
            government_changed_on: None,
            government_review: crate::state::GovernmentReview::None,
            last_governments: [GovernmentKind::NONE; 4],
            anarchy: None,
            government_legacies: BitMask64::EMPTY,
            revived_players: BitMask64::EMPTY,
            territorial_war_turn: None,
            liberation_war_turn: None,
            wars_declared: 0,
            surprise_wars_declared: 0,
            war_initiated_turn: 0,
            surprise_war_turn: None,
            war_received_turn: None,
            city_liberated_turn: None,
            city_captured_turn: None,
            diplomatic_favor: 0,
            lifetime_favor_received: 0,
            lifetime_favor_gained: 0,
            favor_at_activation: 0,
            new_favor: 0,
            emergencies_joined: 0,
            net_loyalty_transfers: 0,
            competition_rewards: Default::default(),
            enacted_policies: BitMask192::default(),
            additional_policy_slots: Vec::new(),
            policy_adjacencies: Vec::new(),
            transferred_bonuses: Vec::new(),
            transferred_specialties: Vec::new(),
            policy_positions: Vec::new(),
            policy_unlocked_this_turn: false,
            last_policy_change: None,
            tech_boosts: BitMask128::EMPTY,
            nalanda_reward: NalandaReward::default(),
            research_gains: 0,
            research_ballot: None,
            repeated_techs: 0,
            repeated_civics: 0,
            current_tech: None,
            queued_techs: Vec::new(),
            tech_progress: vec![0; rules.techs.len()],
            science_overflow: 0,
            civic_boosts: BitMask128::EMPTY,
            current_civic: None,
            queued_civics: Vec::new(),
            civic_progress: vec![0; rules.civics.len()],
            culture_overflow: 0,
            opening_agenda: None,
            civic_agenda: None,
            city_state: None,
            clan_origin: None,
            unique_units: BitMask192::default(),
            unique_districts: BitMask64::EMPTY,
            district_discounts: None,
            unique_buildings: BitMask128::EMPTY,
            unit_counts: vec![0; rules.units.len()],
            unit_production_rounding: Vec::new(),
            extracted_resources: Vec::new(),
            unit_demand: Vec::new(),
            power_fuel: Vec::new(),
            strategic_stock: vec![0; rules.resources.len()],
            hattusa_improved: BitMask64::EMPTY,
            strategic_reservations: Vec::new(),
            shortages: BitMask64::EMPTY,
            // Ancient EraStartRows initialize the trained strength records.
            military_strength: 0,
            air_military_strength: 0,
            naval_military_strength: 0,
            land_military_strength: 0,
            agenda_yields_q8: [0; 4],
            military_strength_without_gold: 0,
            // Independent defenders are spawned, not trained. Free Cities
            // never receive the starting militia strength of a city-state.
            highest_melee_strength: match kind {
                PlayerKind::FreeCities => 0,
                PlayerKind::Major => 20,
                _ => 25,
            },
            highest_ranged_strength: 0,
            highest_bombard_strength: 0,
            gold_spent_levying: 0,
            envoys_available: 0,
            envoys_considered: true,
            influence_points: 0,
            space: SpaceProgress::default(),
            diplomatic_victory_points: 0,
            religion_progress: Default::default(),
            lifetime_culture: 0,
            cumulative_tourism: Vec::new(),
            tourism: TourismProgress::default(),
            luxury_allocations: Vec::new(),
            allocation_resources: Vec::new(),
            free_luxuries: Vec::new(),
            revealed_resources: BitMask64::EMPTY,
            gp_points: [0; GreatPersonClass::COUNT],
            gp_earned: [0; GreatPersonClass::COUNT],
            gp_fractions: Default::default(),
            governor_titles: 0,
            launched_inquisition: false,
            trade_capacity: 0,
            trading_post_reports: Vec::new(),
            training_reports: Vec::new(),
            wonders_lost_plots: Vec::new(),
            barbarians_killed: 0,
            improvements_built: 0,
            cities: Vec::new(),
            primary_regions: Vec::new(),
            free_city_sightings: Vec::new(),
            free_city_threats: Vec::new(),
            units: Vec::new(),
            instances: Default::default(),
            discovered: BitSet::new(plot_count),
            visible: BitSet::new(plot_count),
            surveyed_without_resources: BitSet::new(plot_count),
            detection: BitSet::new(plot_count),
            direct_detection_offsets: Vec::new(),
            detection_offsets: Vec::new(),
            remembered: vec![RememberedPlot::default(); plot_count],
            score: 0,
            score_turn: None,
        }
    }
}

impl Player {
    #[inline]
    pub fn sees_resource(&self, res: &c6_rules::ResourceDef) -> bool {
        self.resource_knowledge().sees_resource(res)
    }
    /// Standard speed. For live offers use free_person_points_at_speed.
    pub fn free_person_points(&self) -> i32 {
        self.free_person_points_at_speed(c6_rules::GameSpeed::Standard)
    }

    pub fn free_person_points_at_speed(&self, speed: c6_rules::GameSpeed) -> i32 {
        i32::from(self.competition_rewards.free_points)
            + if self
                .gp_bonuses
                .contains(c6_rules::great_people::actions::Legacy::FreePersonPoints as usize)
            {
                speed.adjust(100)
            } else {
                0
            }
    }
    /// Standard speed total in hundredths.
    pub fn person_points(&self, class: GreatPersonClass) -> i32 {
        self.person_points_at_speed(class, c6_rules::GameSpeed::Standard)
    }

    /// Hundredths including points that cannot be spent down.
    pub fn person_points_at_speed(
        &self,
        class: GreatPersonClass,
        speed: c6_rules::GameSpeed,
    ) -> i32 {
        self.gp_points[class as usize].saturating_add(100 * self.free_person_points_at_speed(speed))
    }

    #[inline]
    pub fn has_unit_prerequisites(&self, unit: &c6_rules::UnitDef) -> bool {
        unit.prereq_tech.is_none_or(|t| self.has_tech(t))
            && unit.prereq_civic.is_none_or(|c| self.has_civic(c))
    }

    /// Stock XP2 uses mandatory techs and ordinary civics. Both are
    /// unconditional cutoffs, independent of resources or replacements.
    pub fn unit_obsolete(&self, unit: &c6_rules::UnitDef) -> bool {
        unit.obsolete_tech.is_some_and(|t| self.has_tech(t))
            || unit.obsolete_civic.is_some_and(|c| self.has_civic(c))
    }

    /// Permanent district eligibility, independent of unlocks and placement.
    pub fn check_district_access(
        &self,
        rules: &c6_rules::CompiledRules,
        d: &c6_rules::DistrictDef,
    ) -> Result<(), &'static str> {
        if self.leader == Some(c6_rules::Leader::Mvemba) && d.kind == DistrictKind::HolySite {
            return Err("leader cannot build Holy Sites");
        }
        if rules
            .leader(self.leader)
            .is_some_and(|l| l.district(d.kind) != d.kind)
        {
            return Err("replaced by civilization unique");
        }
        if d.unique && !self.unique_districts.contains(d.kind.index()) {
            return Err("unique district unavailable");
        }
        Ok(())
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
    pub fn strategic_amount(&self, kind: ResourceKind) -> i32 {
        self.strategic_stock.get(kind.index()).copied().unwrap_or(0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FreeCity {
    /// Strongest eligible melee, ranged, light cavalry and builder at independence.
    pub recruits: [Option<UnitKind>; 4],
    pub walls: Vec<BuildingKind>,
    pub turns_since_unit: u8,
    pub roster: Vec<UnitId>,
    pub retaliation: Option<Retaliation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Retaliation {
    /// Order in which incidents started across all independent cities.
    pub sequence: u64,
    pub attacker: PlayerId,
    pub city: CityId,
    pub plot: PlotId,
    pub rally: PlotId,
    pub cancelled: bool,
    /// Recruitment can span activations. Losing a member after deployment
    /// does not send the remaining force back through recruitment.
    pub deployed: bool,
    pub members: Vec<UnitId>,
}

mod loyalty;
pub use loyalty::LoyaltyTrend;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CityIdentity {
    /// Fixed by the last nonzero loyalty change, read after the city's activation.
    #[serde(default)]
    pub(crate) transfer: Option<crate::diplomacy::loyalty::Rebellion>,
    #[serde(default)]
    pub independent: Option<Box<FreeCity>>,
    /// A city formerly held by a foreign power was gifted or returned.
    #[serde(default)]
    pub gifted_from: Option<PlayerId>,
    pub inherited_urban_defenses: i16,
    pub fraction_q8: u8,
    /// Most recent nonzero ChangeLoyalty input, before clamping the balance.
    pub last_change_q8: i32,
    /// Direction and remaining turns at the last city conversion check.
    pub trend: LoyaltyTrend,
    pub liberator: Option<PlayerId>,
    /// Major civilizations' cumulative influence during independence.
    pub accumulated: Vec<(PlayerId, i64)>,
    pub rejected: BitMask64,
    /// A cultural accession awaits the recipient's decision.
    pub rebelled_from: Option<PlayerId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct City {
    /// Distinguishes successive owner-local instances of the same global city.
    pub ownership_generation: u32,
    /// The free Monument's modifiers survive CopyBuildings until the
    /// first pillage or removal. Repairs attach only the ordinary copy.
    pub trajan_monument: bool,
    /// The free Monument attaches at full loyalty before DoCityTransferred
    /// writes the capture score without firing OnCityLoyaltyScoreChanged.
    pub initial_monument_culture: bool,
    pub revival_palace: bool,
    /// Whole gold still owed against this city's future income.
    pub siphoned_gold: i32,
    #[serde(default)]
    pub works: Vec<crate::state::works::Work>,
    /// Great Work collections in slot creation order across buildings and wonders.
    pub venues: Vec<crate::state::works::Venue>,
    pub id: CityId,
    pub owner: PlayerId,
    pub original_owner: PlayerId,
    /// A chain of wartime captures preserves the last owner before occupation.
    #[serde(default)]
    pub owner_before_occupation: Option<PlayerId>,
    #[serde(default)]
    pub occupied: bool,
    /// Original occupation charge per affected major, before later decay.
    #[serde(default)]
    pub occupation_grievances: Vec<(PlayerId, i32)>,
    pub is_original_capital: bool,
    /// Founded with no other cities, including after losing every city.
    pub first_city_at_founding: bool,
    pub name: String,
    pub plot: PlotId,
    pub population: u16,
    /// Food stored toward next citizen in hundredths.
    pub food_stored: i32,
    /// Remainder in 1/64 of a hundredth, preserving Q8 growth between turns.
    pub food_fraction: u8,
    /// Q8 ticks left by completed pairs of city growth effects.
    pub growth_rounding_q8: i32,
    pub industry_rounding: policies::IndustryRounding,
    /// Culture stored toward next border tile in hundredths.
    pub culture_stored: i32,
    /// Remainder in 1/64 of a hundredth, preserving Q8 border growth.
    pub culture_fraction: u8,
    /// Count of tiles expanded via culture (for border expansion curve).
    pub culture_border_count: u16,
    /// Last border preview, reused on activation if the tile remains unowned.
    pub next_culture_plot: Option<PlotId>,
    /// Restoring outer plots on transfer adds no annexations. Losing them still counts.
    pub plots_acquired: i32,
    /// Loyalty `0..=100`.
    pub loyalty: i16,
    #[serde(default)]
    pub identity: CityIdentity,
    #[serde(default)]
    pub ever_generated_power: bool,
    /// Consumers whose operating status has changed since RecalculatePower.
    pub pending_power_changes: BitMask128,
    /// Existing power requirements do not observe OnGovernorPromoted.
    pub pending_renewables: Vec<crate::state::governors::RenewableSource>,
    pub power_demand: u16,
    #[serde(default)]
    pub power_supplied: u16,
    /// Local generation at dispatch, including unused power before fuel conversions.
    pub free_power_at_dispatch: u16,
    #[serde(default)]
    pub terrestrial_lasers: u16,
    /// Science VP per activation from this city's expedition and orbital lasers.
    pub orbital_speed: u16,
    pub construction_rounding: policies::ConstructionRounding,
    pub project_rounding: policies::ProjectRounding,
    /// City garrison HP (`0..=200`).
    pub hp: i16,
    pub max_hp: i16,
    /// Outer wall HP (`0` if unwalled).
    pub outer_hp: i16,
    pub outer_max_hp: i16,
    /// Shots restored for the city center at activation.
    pub strikes_remaining: u8,
    pub founded_turn: u32,
    pub territory: Vec<PlotId>,
    /// One plot per worker, including locked workers. The center is free
    /// and implicit. A district may appear once per occupied specialist slot.
    pub worked_plots: Vec<PlotId>,
    pub locked_plots: Vec<PlotId>,
    pub districts: Vec<DistrictId>,
    /// Internal wonder districts, in placement order. Each index counts
    /// ordinary district entries preceding that plot in the city's list.
    pub wonder_districts: Vec<(usize, PlotId)>,
    /// Zoning sites for repeatable districts and center repairs, even at zero progress.
    pub zoning: Vec<DistrictId>,
    /// Great Person effects attached to this city's buildings or build queue.
    pub city_legacies: BitMask64,
    /// CopyBuildings cleared the yields, but the old requirement is still
    /// attached to this faith (NONE if the new city had no religion yet).
    pub erased_follower_yields: Option<ReligionId>,
    /// Grants erased by CopyBuildings while the policy effects remain attached.
    pub erased_building_cards: BitMask192,
    pub erased_building_percent: Vec<(c6_rules::DistrictRole, i32)>,
    /// Ordinary Faith removed by CopyBuildings, in whole points.
    pub erased_consulate_faith: i32,
    pub buildings: BitMask128,
    pub pillaged_buildings: BitMask128,
    /// Free construction can reinstate a trade slot without repairing the building.
    pub regranted_trade_slots: BitMask128,
    /// Scottish Enlightenment grants for Scientists and Engineers, in that order.
    pub scottish_enlightenment: [u16; 2],
    pub lost_basilikoi_grants: u16,
    /// Pillaged buildings whose stored 75% progress was erased by RemoveBuilding.
    pub full_cost_repairs: BitMask128,
    /// SetBuildingPercentComplete stores absolute production. A transferred,
    /// pillaged flood barrier can change price after this credit is seeded.
    pub barrier_repair_credit: Option<(BuildingKind, i32)>,
    /// Current world era at construction or repair. Ancient is implicit.
    pub building_eras: Vec<(BuildingKind, Era)>,
    /// A construction site exists as soon as a building reaches the front,
    /// even before investment, and remains its location after completion.
    pub building_plots: Vec<(BuildingKind, PlotId)>,
    /// PreCreateBuilding may place a repair in another Neighborhood.
    /// The commissioned building remains at its own location throughout.
    pub repair_plots: Vec<(BuildingKind, PlotId)>,
    pub queue: Vec<ProductionOrder>,
    pub previous_production: Option<crate::state::PreviousProduction>,
    pub construction_requests: Vec<crate::state::ConstructionRequest>,
    /// Off-queue work for items without a physical construction site.
    #[serde(default)]
    pub suspended: Vec<ProductionOrder>,
    pub production_overflow: i32,
    #[serde(default)]
    pub overflow_fraction: u8,
    /// Wonder race refunds enter overflow on the next activation.
    #[serde(default)]
    pub production_salvage: i32,
    /// Yield from all project credits since the last DoBuilds reset. Indexed
    /// by ProjectYield. A completed or paused project still pays this income.
    pub project_yields_q8: [i32; 4],
    /// Reset on activation, independent of project completion or queue changes.
    pub used_project_charge: bool,
    pub citizen_focus: CitizenFocus,
    #[serde(default)]
    pub weariness_amenities: u16,
    pub luxury_amenities: i16,
    /// Refreshed after luxury distribution at the owner's resource activation.
    pub park_amenities: u16,
    /// One-time entertainment grants for this instance of the city.
    pub wonder_amenities: u8,
    pub incoming_trade_bonuses: u8,
    pub medici_bank: Option<BuildingKind>,
    pub extra_palace_slots: u8,
    pub military_loyalty: i16,
    pub engineers: crate::state::great_people::EngineerBonuses,
    /// Players that have established trading posts here.
    #[serde(default)]
    pub trading_posts: BitMask64,
    /// Registered foreign routes, including those ending here. New cities
    /// on an existing path do not inherit traffic retroactively.
    pub foreign_routes_passing_through: u32,
    /// Ordered Q8 pressures. ReligionId::NONE is the unaffiliated population.
    pub faiths: Vec<crate::state::CityFaith>,
    /// Positive additions change only one contender. Rebuild both fields
    /// when removing rows, replacing the collection or restoring a game.
    #[serde(skip)]
    pub pressure_total_q8: i64,
    #[serde(skip)]
    pub pressure_leader: usize,
    /// Updated with pressure and population before conversion effects run.
    pub majority: Option<(ReligionId, u16)>,
    pub inherited_religion: crate::state::InheritedReligion,
}

impl City {
    /// Bare city component. Placement, territory and player-specific benefits
    /// belong to the caller.
    pub fn new(owner: PlayerId, plot: PlotId, founded_turn: u32) -> Self {
        Self {
            ownership_generation: 0,
            trajan_monument: false,
            initial_monument_culture: false,
            revival_palace: false,
            siphoned_gold: 0,
            works: Vec::new(),
            venues: Vec::new(),
            id: CityId::NONE,
            owner,
            original_owner: owner,
            owner_before_occupation: None,
            occupied: false,
            occupation_grievances: Vec::new(),
            is_original_capital: false,
            first_city_at_founding: false,
            name: Default::default(),
            plot,
            population: 0,
            food_stored: 0,
            food_fraction: 0,
            growth_rounding_q8: 0,
            industry_rounding: Default::default(),
            culture_stored: 0,
            culture_fraction: 0,
            culture_border_count: 0,
            next_culture_plot: None,
            plots_acquired: 0,
            loyalty: 100,
            identity: Default::default(),
            ever_generated_power: false,
            pending_power_changes: Default::default(),
            pending_renewables: Vec::new(),
            power_demand: 0,
            terrestrial_lasers: 0,
            orbital_speed: 0,
            construction_rounding: Default::default(),
            project_rounding: Default::default(),
            power_supplied: 0,
            free_power_at_dispatch: 0,
            hp: 200,
            max_hp: 200,
            outer_hp: 0,
            outer_max_hp: 0,
            strikes_remaining: 0,
            founded_turn,
            territory: Default::default(),
            worked_plots: Vec::new(),
            locked_plots: Vec::new(),
            districts: Vec::new(),
            wonder_districts: Vec::new(),
            zoning: Vec::new(),
            // PlayerCities receives OnCityBuilt. Only building yield effects
            // consult this snapshot. On transfer CopyBuildings then overwrites
            // the new component from a temporary copy with empty yield arrays.
            erased_follower_yields: None,
            erased_building_cards: Default::default(),
            erased_building_percent: Vec::new(),
            erased_consulate_faith: 0,
            city_legacies: Default::default(),
            buildings: c6_core::BitMask128::EMPTY,
            pillaged_buildings: c6_core::BitMask128::EMPTY,
            scottish_enlightenment: [0; 2],
            lost_basilikoi_grants: 0,
            regranted_trade_slots: c6_core::BitMask128::EMPTY,
            full_cost_repairs: c6_core::BitMask128::EMPTY,
            barrier_repair_credit: None,
            building_eras: Vec::new(),
            building_plots: Vec::new(),
            repair_plots: Vec::new(),
            construction_requests: Vec::new(),
            queue: Vec::new(),
            suspended: Vec::new(),
            production_overflow: 0,
            overflow_fraction: 0,
            previous_production: None,
            production_salvage: 0,
            project_yields_q8: [0; 4],
            used_project_charge: false,
            citizen_focus: CitizenFocus::default(),
            weariness_amenities: 0,
            luxury_amenities: 0,
            park_amenities: 0,
            wonder_amenities: 0,
            incoming_trade_bonuses: 0,
            medici_bank: None,
            extra_palace_slots: 0,
            military_loyalty: 0,
            engineers: Default::default(),
            trading_posts: Default::default(),
            foreign_routes_passing_through: 0,
            faiths: Vec::new(),
            pressure_total_q8: 0,
            pressure_leader: 0,
            majority: None,
            inherited_religion: Default::default(),
        }
    }

    pub fn loyalty_q8(&self) -> i32 {
        i32::from(self.loyalty) * 256 + i32::from(self.identity.fraction_q8)
    }

    pub fn change_loyalty_q8(&mut self, delta: i32) {
        if delta != 0 {
            self.identity.last_change_q8 = delta;
            self.set_loyalty_q8(self.loyalty_q8() + delta);
        }
    }

    /// Initialize or restore a balance without recording a loyalty event.
    pub fn set_loyalty_q8(&mut self, value: i32) {
        let value = value.clamp(0, 100 * 256);
        self.loyalty = (value / 256) as i16;
        self.identity.fraction_q8 = (value % 256) as u8;
    }

    #[inline]
    pub fn building_plot(&self, kind: BuildingKind) -> Option<PlotId> {
        self.building_plots
            .iter()
            .find_map(|&(k, p)| (kind == k).then_some(p))
    }

    pub fn construction_plot(&self, kind: BuildingKind) -> Option<PlotId> {
        if self.has_building(kind) {
            self.repair_plots
                .iter()
                .find_map(|&(k, plot)| (k == kind).then_some(plot))
        } else {
            self.building_plot(kind)
        }
    }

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

    pub fn district_activity<'a>(
        &self,
        rules: &'a c6_rules::CompiledRules,
    ) -> Option<&'a c6_rules::DistrictActivity> {
        let ProductionItem::Project(kind) = self.active_order()?.item else {
            return None;
        };
        rules.projects.get(kind.index())?.activity.as_ref()
    }
}

mod policies;
pub use policies::{ConstructionRounding, IndustryRounding, ProjectRounding};
mod power;
mod resource_rates;
pub use resource_rates::ResourceRate;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct District {
    /// Permanent slots granted again on building repairs. The initial
    /// grants are recoverable from the buildings on this district.
    pub repair_air_slots: i32,
    pub extra_regional_range: u8,
    pub extra_regional_production: u8,
    pub extra_regional_entertainment: u8,
    /// Whole production fixed at placement, including for later repairs.
    #[serde(default)]
    pub construction_cost: i32,
    /// Invested production in hundredths while the site is off the queue.
    #[serde(default)]
    pub suspended_progress: i32,
    #[serde(default)]
    pub suspended_fraction: u8,
    /// Non-center sites spend their own shots.
    pub strikes_remaining: u8,
    pub last_damage_turn: Option<u32>,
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

mod unit;
pub use unit::Unit;

mod trade;
pub(in crate::state) use trade::Itinerary;
pub use trade::{TradeHistory, TradeRoute};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Religion {
    pub id: ReligionId,
    pub founder: PlayerId,
    pub holy_city: CityId,
    /// NONE until the Founder slot has been chosen.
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
