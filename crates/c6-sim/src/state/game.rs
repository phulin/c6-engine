//! Serializable game data. Catalogs are shared by content selection and indexes rebuild on load.

use crate::state::{
    board::Board,
    diplomacy::DiplomacyMatrix,
    entities::{BarbarianCamp, City, District, Phase, Player, Religion, TradeRoute, Unit, Victory},
    world_mut::WorldMut,
};
use c6_core::{
    BitMask64, BitSet, CityId, DistrictId, EntityStore, PlayerId, PlotId, ReligionId, RngStreams,
    TradeRouteId, UnitId, WonderKind,
};
use c6_rules::{CompiledRules, Content, Era};
use serde::{Deserialize, Serialize};

/// A remaining step in a standing movement order. The next step is last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waypoint {
    pub plot: PlotId,
    pub turn: u32,
    pub tunnel: bool,
    /// The first unseen step or an unseen destination at path generation.
    pub unseen: bool,
}

/// City regions acquired during play. Not part of an observer's player
/// record since a city radius can include unknown land.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) struct ExplorationRegions {
    pub primary: BitSet,
    pub secondary: BitSet,
    pub known: BitSet,
}

pub const SNAPSHOT_VERSION: u32 = 410;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) enum QueuedOperation {
    Order {
        order: crate::state::StandingOrder,
        avoid_capture: bool,
        steps: Vec<Waypoint>,
    },
    // The sampled destination stays private even while the teleport is active.
    Teleport {
        plot: PlotId,
        pushed: u32,
    },
}

/// The first government enacted at a tier, even after changing within it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentMoment {
    pub government: c6_core::GovernmentKind,
    pub tier: u8,
    pub turn: u32,
    pub world_era: Era,
    pub world_first: bool,
    pub era_score: u32,
}

/// The type that earned a strategic, domain or formation first survives
/// upgrades and losses. Only domain moments carry the player's own era.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitMoment {
    pub key: MomentKey,
    pub unit: c6_core::UnitKind,
    pub turn: u32,
    pub world_era: Era,
    pub player_era: Option<Era>,
    pub world_first: bool,
    pub era_score: u32,
}

/// RouteChanged copies the names in discovery order. City IDs and
/// ownership may change after the historic moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RailroadConnection {
    pub turn: u32,
    pub plot: PlotId,
    pub cities: [String; 2],
    pub world_first: bool,
}

/// World construction limits count original completions even after the
/// building and its host district or city have been destroyed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) enum WonderStatus {
    Unbuilt,
    Standing(CityId),
    Destroyed,
}

fn read_version<'de, D: serde::Deserializer<'de>>(input: D) -> Result<u32, D::Error> {
    let version = u32::deserialize(input)?;
    if version != SNAPSHOT_VERSION {
        return Err(serde::de::Error::custom(format!(
            "unsupported snapshot version {version}, expected {SNAPSHOT_VERSION}"
        )));
    }
    Ok(version)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingCapture {
    pub city: CityId,
    pub previous_owner: PlayerId,
}

/// Persistent identifiers for historical events that outlive city ownership,
/// religious pressure entries and even the settlement itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MomentKey {
    ReligionFounded(ReligionId, PlotId),
    MaxBeliefs,
    WartimeConversion(PlotId),
    HolyCityConversion(ReligionId),
    GovernmentTier(u8),
    AllGovernorsAppointed,
    GovernorFullyPromoted,
    LargestByThreeCities,
    SettledNearWonder(c6_core::NaturalWonderKind),
    SettledNearVolcano,
    SettledNearFloodplain,
    CitySize(u16),
    UniqueBuilding(c6_core::BuildingKind),
    UniqueDistrict(c6_core::DistrictKind),
    UniqueImprovement(c6_core::ImprovementKind),
    FullDistrict(c6_core::DistrictKind),
    HighAdjacency(c6_core::DistrictKind),
    Canal,
    Neighborhood,
    DisasterFertility,
    RenewableEnergy,
    SeasideResort,
    MountainTunnel,
    DiscoveredContinent(u8),
    DiscoveredWonder(c6_core::NaturalWonderKind),
    Circumnavigated,
    ForeignPost(PlayerId),
    PostInEveryEmpire,
    ReturnedCity(PlotId),
    FirstSuzerain(PlayerId),
    UniqueUnit(c6_core::UnitKind),
    StrategicUnit(c6_core::ResourceKind),
    FirstShip,
    FirstAircraft,
    Formation {
        naval: bool,
        rank: c6_rules::MilitaryFormation,
    },
    Veteran,
    MasterSpy,
    CommanderVictory(c6_rules::great_people::IndividualId),
    Inquisition,
    ResourcePower,
    TourismBomb,
    CoastalFloodPrevented,
    RiverFloodPrevented,
    RailroadConnection,
    Industry,
    LuxuryMonopoly,
    Corporation,
}

/// AI_EVENT_UNIT_CAPTURED carries these identities even if one
/// participant has already moved away by the next command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarbarianCapture {
    pub sequence: u64,
    pub civilian: UnitId,
    pub captor: UnitId,
    pub origin: PlotId,
    pub destination: Option<PlotId>,
}

impl BarbarianCapture {
    /// A city assault can take over an existing guard, but cannot
    /// reclaim a soldier assigned to an escort after the assault began.
    /// Ordinary raids and prisoners never participate in this transfer.
    pub fn blocks_recruitment(self, unit: UnitId, tribe: &crate::state::Tribe) -> bool {
        self.civilian == unit
            || self.captor == unit
                && match tribe.muster {
                    Some(m) => !m.assault || self.sequence > tribe.expedition_sequence,
                    None => tribe.queued_assault() != Some(true),
                }
    }
}

/// Arrival order is gameplay state. A civilian arriving after a support unit
/// must remain second even if its ID precedes the support unit's ID.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) struct Placements {
    pub(in crate::state) serial: u64,
    arrivals: Vec<u64>,
    // The map keeps empty layers, so live occupants cannot reconstruct this.
    secondary_layers: [u8; 3],
    // Independent chronology for each seat. An incident can start a
    // controller between activations, before the driver can observe it.
    pub(in crate::state) barbarian_sequence: u64,
    pub(in crate::state) independent_sequence: u64,
    pub(in crate::state) barbarian_captures: Vec<BarbarianCapture>,
    pub(in crate::state) captured_from: Vec<(UnitId, PlayerId)>,
}

impl Placements {
    pub(in crate::state) fn register(&mut self, layer: u8) {
        if layer != c6_rules::UnitDef::PRIMARY && !self.secondary_layers.contains(&layer) {
            *self
                .secondary_layers
                .iter_mut()
                .find(|v| **v == 0)
                .expect("secondary map layer") = layer;
        }
    }

    #[inline]
    pub(in crate::state) fn arrive(&mut self, id: UnitId) {
        self.serial += 1;
        // Rejected initial placements consume unit IDs without arriving.
        if id.index() >= self.arrivals.len() {
            self.arrivals.resize(id.index() + 1, 0);
        }
        self.arrivals[id.index()] = self.serial;
    }
}

/// Only the selection is part of a snapshot. The registry owns the catalog.
#[derive(Clone, Copy)]
struct GameRules(&'static CompiledRules);

impl Eq for GameRules {}
impl PartialEq for GameRules {
    fn eq(&self, other: &Self) -> bool {
        self.0.content == other.0.content
    }
}
impl std::fmt::Debug for GameRules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.content.fmt(f)
    }
}
impl Serialize for GameRules {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.content.serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for GameRules {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(Content::deserialize(deserializer)?.compiled()))
    }
}

// Keep the deserializer for bare snapshot fields private. Every public
// deserialize path must return a fully indexed GameState.
macro_rules! game_state {
    ($($fields:tt)*) => {
        #[derive(Clone, Debug, PartialEq, Eq, Serialize)]
        pub struct GameState {
            #[serde(skip)]
            pub(super) derived: super::derived::Cache,
            $($fields)*
        }

        impl<'de> Deserialize<'de> for GameState {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                #[derive(Deserialize)]
                #[serde(remote = "GameState")]
                struct Snapshot {
                    #[serde(skip)]
                    derived: super::derived::Cache,
                    $($fields)*
                }
                let mut state = Snapshot::deserialize(deserializer)?;
                state.build_indexes();
                Ok(state)
            }
        }
    };
}

game_state! {
    #[serde(deserialize_with = "read_version")]
    pub(in crate::state) schema_version: u32,
    #[serde(rename = "content")]
    rules: GameRules,
    pub(in crate::state) seed: u64,
    pub(in crate::state) map_seed: u64,
    pub(in crate::state) turn: u32,
    pub(in crate::state) turn_limit: u32,
    pub(in crate::state) custom_turn_limit: bool,
    start_era: Era,
    start_turn: u32,
    game_speed: c6_rules::GameSpeed,
    pub(in crate::state) world_era: Era,
    pub(in crate::state) era_start_turn: u32,
    pub(in crate::state) era_transition_turn: Option<u32>,
    #[serde(default)]
    pub(in crate::state) created_products: [u8; c6_rules::works::Product::ALL.len()],
    /// Includes work identities supplied directly by scenario setup.
    pub(in crate::state) created_relics: BitMask64,
    pub(in crate::state) relic_history: Vec<crate::state::works::Relic>,
    pub(in crate::state) archaeology: crate::state::archaeology::Archaeology,
    pub(in crate::state) exploration: Vec<ExplorationRegions>,
    pub(in crate::state) history: Vec<(PlayerId, MomentKey)>,
    pub(in crate::state) government_moments: Vec<(PlayerId, GovernmentMoment)>,
    pub(in crate::state) unit_moments: Vec<(PlayerId, UnitMoment)>,
    pub(in crate::state) railroads: Vec<(PlayerId, RailroadConnection)>,
    pub(in crate::state) active_player: PlayerId,
    pub(in crate::state) revived_this_turn: BitMask64,
    pub(in crate::state) phase: Phase,
    pub(in crate::state) external_controllers: BitMask64,
    pub(crate) initial_danger: Option<Box<crate::movement::CivilianDanger>>,
    #[serde(default)]
    pub(in crate::state) pending_capture: Option<PendingCapture>,
    pub(in crate::state) victory: Option<Victory>,
    pub(in crate::state) victory_options: crate::state::VictoryOptions,
    pub(in crate::state) victory_order: crate::state::victory::VictoryOrder,
    pub(in crate::state) had_units: BitMask64,
    pub(in crate::state) had_cities: BitMask64,
    // Stock name reservations survive renaming and razing.
    #[serde(default)]
    pub(in crate::state) used_city_names: Vec<u16>,
    #[serde(default)]
    pub(in crate::state) fallout: Vec<(PlotId, u32)>,
    #[serde(default)]
    pub(in crate::state) fired_silos: Vec<PlotId>,
    #[serde(default)]
    pub(in crate::state) parks: Vec<crate::state::works::Park>,
    pub(in crate::state) climate: crate::state::climate::Climate,
    pub(in crate::state) board: Board,
    pub(in crate::state) players: EntityStore<PlayerId, Player>,
    pub(in crate::state) cities: EntityStore<CityId, City>,
    pub(in crate::state) districts: EntityStore<DistrictId, District>,
    #[serde(default)]
    pub(in crate::state) flights: Vec<crate::state::air::Flight>,
    #[serde(default)]
    pub(in crate::state) operations:Vec<(UnitId,QueuedOperation)>,
    pub(in crate::state) waypoints: Vec<(UnitId, Vec<Waypoint>)>,
    pub(in crate::state) units: EntityStore<UnitId, Unit>,
    pub(in crate::state) placed_sight: Vec<crate::state::reports::PlacedSight>,
    pub(in crate::state) placements: Placements,
    /// Members left behind by partial placement, including a sole survivor.
    pub(in crate::state) displaced: Vec<(UnitId, PlotId)>,
    pub(in crate::state) escorts: Vec<crate::state::world_mut::escorts::EscortGroup>,
    pub(in crate::state) unit_grants: Vec<crate::state::UnitGrants>,
    pub(in crate::state) trade_routes: EntityStore<TradeRouteId, TradeRoute>,
    /// Directed edges in creation order, including failed idle searches.
    /// An active route holds its path until the edge becomes idle again.
    pub(in crate::state) trade_edges: Vec<crate::state::entities::Itinerary>,
    /// Append-only, indexed by ReligionId in founding order. Identities
    /// persist through loss of the last follower, holy city or founder.
    pub(in crate::state) religion_identities: Vec<c6_rules::ReligionIdentity>,
    pub(in crate::state) religions: EntityStore<ReligionId, Religion>,
    pub(in crate::state) pantheon_founder: Option<PlayerId>,
    pub(in crate::state) pantheons_claimed: BitMask64,
    pub(in crate::state) research: Option<crate::state::research::Research>,
    pub(in crate::state) great_people: crate::state::great_people::GreatPeople,
    #[serde(default)]
    pub(in crate::state) quests: crate::state::quests::Quests,
    pub(in crate::state) congress: crate::state::congress::Congress,
    pub(in crate::state) intelligence: crate::state::intelligence::Intelligence,
    pub(in crate::state) diplomacy: DiplomacyMatrix,
    pub(in crate::state) camps: Vec<BarbarianCamp>,
    #[serde(default)]
    pub(in crate::state) tribes: Vec<crate::state::Tribe>,
    pub(in crate::state) clan_claim_counter: Option<u32>,
    pub(in crate::state) clan_seats: Vec<(c6_rules::CityState, c6_rules::Difficulty)>,
    #[serde(default)]
    pub(in crate::state) raid_cooldowns: Vec<u32>,
    /// Lifetime construction and current ownership indexed by `WonderKind::index()`.
    pub(in crate::state) wonders_built: Vec<WonderStatus>,
    pub(in crate::state) starting_majors: u8,
    pub(in crate::state) rng: RngStreams,
}

/// Parameters fixed when the board becomes a game, independent of its roster.
#[derive(Clone, Copy, Debug)]
pub struct GameSettings {
    pub content: Content,
    pub seed: u64,
    pub map_seed: u64,
    pub speed: c6_rules::GameSpeed,
    pub start_era: Era,
    pub turn_limit: u32,
    /// Measure the limit from the start turn. Zero disables either limit.
    pub custom_turn_limit: bool,
    pub victories: crate::state::VictoryOptions,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            content: Content::INSTALLED,
            seed: 1,
            map_seed: 1,
            speed: c6_rules::GameSpeed::Standard,
            start_era: Era::Ancient,
            turn_limit: 500,
            custom_turn_limit: false,
            victories: Default::default(),
        }
    }
}

impl GameState {
    pub fn rules(&self) -> &'static CompiledRules {
        self.rules.0
    }

    pub fn new(board: Board, settings: GameSettings) -> Self {
        let GameSettings {
            seed,
            map_seed,
            turn_limit,
            content,
            speed: game_speed,
            start_era,
            custom_turn_limit,
            victories,
        } = settings;
        let rules = content.compiled();
        let start_era = start_era.start();
        let year = c6_rules::Calendar::StandardFromStartEra(start_era).start_year();
        let start_turn = c6_rules::Calendar::Standard.turn_from_date(game_speed, year, 0);
        let mut state = Self {
            game_speed,
            start_era,
            start_turn,
            custom_turn_limit,
            derived: Default::default(),
            schema_version: SNAPSHOT_VERSION,
            rules: GameRules(rules),
            seed,
            map_seed,
            turn: start_turn,
            turn_limit,
            world_era: start_era,
            era_start_turn: start_turn,
            era_transition_turn: None,
            archaeology: Default::default(),
            exploration: Vec::new(),
            history: Vec::new(),
            government_moments: Vec::new(),
            unit_moments: Vec::new(),
            railroads: Vec::new(),
            created_products: [0; c6_rules::works::Product::ALL.len()],
            created_relics: BitMask64::EMPTY,
            relic_history: Vec::new(),
            active_player: PlayerId::new(0),
            revived_this_turn: BitMask64::EMPTY,
            phase: Phase::Decisions,
            external_controllers: Default::default(),
            initial_danger: None,
            pending_capture: None,
            victory: None,
            victory_options: victories,
            victory_order: crate::state::victory::VictoryOrder::default(),
            had_units: BitMask64::EMPTY,
            had_cities: BitMask64::EMPTY,
            used_city_names: Vec::new(),
            fallout: Vec::new(),
            fired_silos: Vec::new(),
            parks: Vec::new(),
            climate: Default::default(),
            board,
            players: EntityStore::new(),
            cities: EntityStore::new(),
            districts: EntityStore::new(),
            flights: Vec::new(),
            operations: Vec::new(),
            waypoints: Vec::new(),
            units: EntityStore::new(),
            placed_sight: Vec::new(),
            placements: Placements::default(),
            displaced: Vec::new(),
            escorts: Vec::new(),
            unit_grants: Vec::new(),
            trade_routes: EntityStore::new(),
            trade_edges: Vec::new(),
            religions: EntityStore::new(),
            religion_identities: Vec::new(),
            pantheon_founder: None,
            pantheons_claimed: BitMask64::EMPTY,
            research: None,
            great_people: Default::default(),
            quests: Default::default(),
            congress: Default::default(),
            intelligence: Default::default(),
            diplomacy: DiplomacyMatrix::default(),
            camps: Vec::new(),
            tribes: Vec::new(),
            clan_claim_counter: None,
            clan_seats: Vec::new(),
            raid_cooldowns: Vec::new(),
            wonders_built: vec![WonderStatus::Unbuilt; rules.wonders.len()],
            starting_majors: 0,
            rng: RngStreams::new(seed, map_seed),
        };
        state.build_indexes();
        state
    }

    #[inline]
    pub fn placed_sight(&self) -> &[crate::state::reports::PlacedSight] {
        &self.placed_sight
    }

    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }

    #[inline]
    pub fn seed(&self) -> u64 {
        self.seed
    }

    #[inline]
    pub fn map_seed(&self) -> u64 {
        self.map_seed
    }

    #[inline]
    pub fn turn(&self) -> u32 {
        self.turn
    }

    #[inline]
    pub fn game_speed(&self) -> c6_rules::GameSpeed {
        self.game_speed
    }

    #[inline]
    pub fn calendar_month(&self) -> i32 {
        c6_rules::Calendar::Standard.turn_month(self.game_speed(), self.turn)
    }

    pub fn calendar_year(&self) -> i32 {
        c6_rules::Calendar::Standard.turn_year(self.game_speed(), self.turn)
    }

    #[inline]
    pub fn start_era(&self) -> Era {
        self.start_era
    }
    pub fn start_turn(&self) -> u32 {
        self.start_turn
    }
    pub fn elapsed_turns(&self) -> u32 {
        self.turn.saturating_sub(self.start_turn)
    }
    pub fn turn_limit(&self) -> u32 {
        self.turn_limit
    }

    #[inline]
    pub fn available_products(&self, k: c6_rules::works::Product) -> u8 {
        0b11111 & !self.created_products[k as usize]
    }

    /// In creation order, independent of later movement, ownership or loss.
    pub fn relic_history(&self) -> &[crate::state::works::Relic] {
        &self.relic_history
    }

    pub fn available_relics(&self) -> BitMask64 {
        BitMask64(((1 << 24) - 1) & !self.created_relics.0)
    }

    /// Search in order of city history, linked regions, then regions known at activation.
    pub fn exploration_regions(&self, owner: PlayerId) -> [&BitSet; 3] {
        let regions = &self.exploration[owner.index()];
        [&regions.primary, &regions.secondary, &regions.known]
    }

    pub fn government_moments(&self, player: PlayerId) -> impl Iterator<Item = &GovernmentMoment> {
        self.government_moments
            .iter()
            .filter_map(move |(owner, item)| (*owner == player).then_some(item))
    }

    pub fn unit_moments(&self, player: PlayerId) -> impl Iterator<Item = &UnitMoment> {
        self.unit_moments
            .iter()
            .filter_map(move |(owner, item)| (*owner == player).then_some(item))
    }

    pub fn first_railroad(&self, player: PlayerId) -> Option<&RailroadConnection> {
        self.railroads
            .iter()
            .find(|(id, _)| *id == player)
            .map(|(_, record)| record)
    }

    pub fn history(&self) -> &[(PlayerId, MomentKey)] {
        &self.history
    }

    #[inline]
    pub fn world_era(&self) -> Era {
        self.world_era
    }

    #[inline]
    pub fn era_start_turn(&self) -> u32 {
        self.era_start_turn
    }

    /// Fixed once the next era countdown starts.
    #[inline]
    pub fn era_transition_turn(&self) -> Option<u32> {
        self.era_transition_turn
    }

    #[inline]
    pub fn active_player(&self) -> PlayerId {
        self.active_player
    }

    /// A restored player is alive immediately but has already completed
    /// its activation for this world turn.
    #[inline]
    pub fn revived_this_turn(&self, player: PlayerId) -> bool {
        self.revived_this_turn.contains(player.index())
    }

    #[inline]
    pub fn external_controller(&self, actor: PlayerId) -> bool {
        self.external_controllers.contains(actor.index())
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    #[inline]
    pub fn pending_capture(&self) -> Option<PendingCapture> {
        self.pending_capture
    }

    #[inline]
    pub fn team_of(&self, id: PlayerId) -> Option<c6_core::TeamId> {
        let team = self.players().get(id)?.team;
        team.is_some().then_some(team)
    }

    pub fn same_team(&self, a: PlayerId, b: PlayerId) -> bool {
        self.team_of(a)
            .is_some_and(|team| self.team_of(b) == Some(team))
    }

    /// XP2 reports a team victory. The scalar winner is the first
    /// surviving member in seat order, including when a teammate qualified.
    pub fn team_representative(&self, id: PlayerId) -> Option<PlayerId> {
        let team = self.team_of(id)?;
        self.players()
            .iter()
            .find_map(|(other, p)| (p.alive && p.team == team).then_some(other))
    }

    pub fn winning_team(&self) -> Option<c6_core::TeamId> {
        self.team_of(self.victory()?.winner)
    }

    pub fn victory(&self) -> Option<Victory> {
        self.victory
    }

    #[inline]
    pub fn fallout(&self, plot: PlotId) -> u32 {
        self.fallout
            .iter()
            .find(|(id, _)| *id == plot)
            .map_or(0, |(_, until)| until.saturating_sub(self.turn))
    }

    pub fn has_fallout(&self) -> bool {
        !self.fallout.is_empty()
    }

    pub fn silo_fired(&self, plot: PlotId) -> bool {
        self.fired_silos.contains(&plot)
    }

    pub fn parks(&self) -> &[crate::state::works::Park] {
        &self.parks
    }

    pub fn in_park(&self, plot: PlotId) -> bool {
        self.parks.iter().any(|park| park.plots.contains(&plot))
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    #[inline]
    pub fn players(&self) -> &EntityStore<PlayerId, Player> {
        &self.players
    }

    #[inline]
    pub fn cities(&self) -> &EntityStore<CityId, City> {
        &self.cities
    }

    #[inline]
    pub fn districts(&self) -> &EntityStore<DistrictId, District> {
        &self.districts
    }

    /// Center defense and attacks live on City. Damage timing and all
    /// other district fields still belong to the individual site.
    pub fn district_snapshot(&self, id: DistrictId) -> Option<District> {
        let mut site = *self.districts.get(id)?;
        let city = self.cities.get(site.city)?;
        if city.plot == site.plot {
            site.hp = city.hp;
            site.max_hp = city.max_hp;
            site.outer_hp = city.outer_hp;
            site.outer_max_hp = city.outer_max_hp;
            site.strikes_remaining = city.strikes_remaining;
        }
        Some(site)
    }

    #[inline]
    pub fn flights(&self) -> &[crate::state::air::Flight] {
        &self.flights
    }

    pub fn flight(&self, unit: UnitId) -> Option<&crate::state::air::Flight> {
        self.flights.iter().find(|f| f.unit == unit)
    }

    /// The primary grid exists from setup. Additional grids are appended
    /// on first placement, even if that unit has since left the map.
    pub fn unit_layers(&self) -> impl Iterator<Item = u8> + use<> {
        std::iter::once(c6_rules::UnitDef::PRIMARY).chain(
            self.placements
                .secondary_layers
                .into_iter()
                .take_while(|&v| v != 0),
        )
    }

    pub fn arrival_order(&self, id: UnitId) -> u64 {
        self.placements.arrivals[id.index()]
    }

    pub fn barbarian_captures(&self) -> &[BarbarianCapture] {
        &self.placements.barbarian_captures
    }

    /// The pre-capture owner recorded when a replacement unit was created.
    pub fn captured_from(&self, id: UnitId) -> Option<PlayerId> {
        self.placements
            .captured_from
            .iter()
            .find(|(u, _)| *u == id)
            .map(|(_, p)| *p)
    }

    #[inline]
    pub fn units(&self) -> &EntityStore<UnitId, Unit> {
        &self.units
    }

    #[inline]
    pub fn trade_routes(&self) -> &EntityStore<TradeRouteId, TradeRoute> {
        &self.trade_routes
    }

    #[inline]
    pub fn religion_identity(&self, id: ReligionId) -> Option<&c6_rules::ReligionIdentity> {
        self.religion_identities.get(id.index())
    }

    /// The founding screen checks the definition alone. Display names can repeat.
    pub fn available_religions(&self) -> impl Iterator<Item = c6_rules::ReligionKind> + '_ {
        c6_rules::ReligionKind::ALL.into_iter().filter(|&kind| {
            !self
                .religion_identities
                .iter()
                .any(|identity| identity.kind() == kind)
        })
    }

    /// Shorthand commands select the first free named entry in screen order.
    pub fn default_religion(&self) -> Option<c6_rules::ReligionIdentity> {
        self.available_religions()
            .find(|kind| !kind.requires_custom_name())
            .map(|kind| kind.identity(None))
    }

    pub fn religions(&self) -> &EntityStore<ReligionId, Religion> {
        &self.religions
    }

    #[inline]
    pub fn pantheon_founder(&self) -> Option<PlayerId> {
        self.pantheon_founder
    }

    #[inline]
    pub fn pantheons_claimed(&self) -> BitMask64 {
        self.pantheons_claimed
    }

    #[inline]
    pub fn great_people(&self) -> &crate::state::great_people::GreatPeople {
        &self.great_people
    }

    #[inline]
    pub fn starting_majors(&self) -> u8 {
        self.starting_majors
    }

    #[inline]
    pub fn intelligence(&self) -> &crate::state::intelligence::Intelligence {
        &self.intelligence
    }

    pub fn congress(&self) -> &crate::state::congress::Congress {
        &self.congress
    }

    pub fn diplomacy(&self) -> &DiplomacyMatrix {
        &self.diplomacy
    }

    #[inline]
    /// None outside Barbarian Clans. The mode persists after the last conversion.
    pub fn clan_claim_counter(&self) -> Option<u32> {
        self.clan_claim_counter
    }

    pub fn clan_seats(&self) -> &[(c6_rules::CityState, c6_rules::Difficulty)] {
        &self.clan_seats
    }

    pub fn tribes(&self) -> &[crate::state::Tribe] {
        &self.tribes
    }

    pub fn raid_allowed_turn(&self, target: PlayerId) -> u32 {
        self.raid_cooldowns
            .get(target.index())
            .copied()
            .unwrap_or(0)
    }

    pub fn camps(&self) -> &[BarbarianCamp] {
        &self.camps
    }

    #[inline]
    pub fn wonder_city(&self, kind: WonderKind) -> Option<CityId> {
        match *self.wonders_built.get(kind.index())? {
            WonderStatus::Standing(city) => Some(city),
            _ => None,
        }
    }

    /// CityAttributes::IsWonderComplete tests ownership by building type.
    /// A secondary construction marker can pass without hosting a second
    /// building. Effects, damage and destruction use Board::wonder instead.
    pub fn completed_wonder_at(&self, plot: PlotId) -> Option<WonderKind> {
        self.board.wonder(plot).or_else(|| {
            let site = self.board.wonder_site(plot)?;
            (self.wonder_city(site.kind) == Some(site.city)
                && self.board.city_owner(plot) == Some(site.city))
            .then_some(site.kind)
        })
    }

    /// Physical ownership continues during pillage. Recurring effects require operation.
    pub fn operating_wonder_city(&self, kind: WonderKind) -> Option<CityId> {
        self.wonder_city(kind)
            .filter(|_| !self.board.wonder_pillaged(kind))
    }

    pub fn wonder_ever_built(&self, kind: WonderKind) -> bool {
        self.wonders_built
            .get(kind.index())
            .is_some_and(|&status| status != WonderStatus::Unbuilt)
    }

    #[inline]
    pub fn rng(&self) -> &RngStreams {
        &self.rng
    }

    /// Explicit wars and the standing hostilities of the hidden seats.
    #[inline]
    pub fn is_at_war(&self, a: PlayerId, b: PlayerId) -> bool {
        use crate::state::PlayerKind::{Barbarian, CityState, FreeCities, Major};
        if a == b {
            return false;
        }
        self.diplomacy.at_war(a, b)
            || self
                .players
                .get(a)
                .zip(self.players.get(b))
                .is_some_and(|(a, b)| {
                    matches!(
                        (a.kind, b.kind),
                        (Barbarian, CityState | Major)
                            | (CityState | Major, Barbarian)
                            | (FreeCities, Major)
                            | (Major, FreeCities)
                    )
                })
    }

    fn resource_patron(&self, player: &Player) -> Option<&Player> {
        if player.kind != crate::state::PlayerKind::CityState {
            return None;
        }
        self.players.get(self.suzerain(player.id)?)
    }

    pub fn resource_visibility(
        &self,
        id: PlayerId,
    ) -> Option<crate::state::entities::ResourceVisibility> {
        let player = self.players.get(id)?;
        Some(crate::state::entities::ResourceVisibility {
            own: player.resource_knowledge(),
            patron: self.resource_patron(player).map(Player::resource_knowledge),
        })
    }

    pub fn sees_resource(&self, player: &Player, res: &c6_rules::ResourceDef) -> bool {
        player.sees_resource(res)
            || self
                .resource_patron(player)
                .is_some_and(|p| p.sees_resource(res))
    }

    /// XP2 Influence::GetTokensReceived. Virtual envoys never consume a token
    /// or change eligibility for the first physically sent envoy.
    pub fn effective_envoys(&self, sender: PlayerId, minor: PlayerId) -> i32 {
        let sent = i32::from(self.diplomacy.get(sender, minor).envoys_sent);
        if let Some((city, multiplier)) = self.players.get(sender).and_then(Player::ambassador)
            && sender != minor
            && self.cities.get(city).is_some_and(|c| c.owner == minor)
        {
            return (sent + 2) * multiplier;
        }
        sent
    }

    /// XP2 Influence::GetMostTokensReceived counts virtual tokens even on a tie.
    pub fn most_envoys(&self, minor: PlayerId) -> i32 {
        self.players
            .iter()
            .filter(|(_, p)| p.alive && p.kind == crate::state::PlayerKind::Major)
            .map(|(id, _)| self.effective_envoys(id, minor))
            .max()
            .unwrap_or(0)
    }

    /// Suzerain of a City-State (unique major player with >= 3 envoys and strictly most envoys).
    pub fn suzerain(&self, city_state: PlayerId) -> Option<PlayerId> {
        if !self
            .players
            .get(city_state)
            .is_some_and(|p| p.alive && p.kind == crate::state::PlayerKind::CityState)
        {
            return None;
        }
        let mut best_player = None;
        let mut best_envoys = 2; // must have >= 3
        let mut tied = false;
        for (pid, p) in self.players.iter() {
            if !p.alive || p.kind != crate::state::entities::PlayerKind::Major {
                continue;
            }
            let envoys = self.effective_envoys(pid, city_state);
            if envoys > best_envoys {
                best_envoys = envoys;
                best_player = Some(pid);
                tied = false;
            } else if envoys == best_envoys && best_player.is_some() {
                tied = true;
            }
        }
        if tied { None } else { best_player }
    }

    /// XP2 PlayerIsSuzerain requirement. Economic partners share the city-state
    /// bonus, while levy rights, envoy counts and sight use the actual suzerain.
    pub fn receives_suzerain_bonus(&self, player: PlayerId, city_state: PlayerId) -> bool {
        if !self.diplomacy().city_state_peace(player, city_state) {
            return false;
        }
        // Three envoys are the least that can lead. Finding who does means
        // comparing every player.
        let ally = self.ally_at_level(player, c6_rules::Alliance::Economic, 3);
        if ally.is_none() && self.effective_envoys(player, city_state) < 3 {
            return false;
        }
        if let Some(kind) = self.players().get(city_state).and_then(|p| p.city_state)
            && self
                .congress()
                .outcome(crate::state::congress::Target::CityStates(kind.category()))
                == Some(false)
        {
            return false;
        }
        self.suzerain(city_state)
            .is_some_and(|owner| owner == player || ally == Some(owner))
    }

    pub(crate) fn mapped_building(
        &self,
        owner: PlayerId,
        kind: c6_core::BuildingKind,
    ) -> c6_core::BuildingKind {
        self.rules()
            .leader(self.players.get(owner).and_then(|p| p.leader))
            .map_or(kind, |leader| leader.building(kind))
    }

    /// Check the live envoy lead and Economic alliance sharing for a named minor.
    pub fn has_city_state_bonus(&self, player: PlayerId, city: c6_rules::CityState) -> bool {
        self.players.iter().any(|(id, p)| {
            p.alive
                && p.kind == crate::state::entities::PlayerKind::CityState
                && p.city_state == Some(city)
                && self.receives_suzerain_bonus(player, id)
        })
    }

    /// Helper: look up the city centered on `plot`, if any.
    #[inline]
    pub fn city_at_plot(&self, plot: PlotId) -> Option<(CityId, &City)> {
        let cid = self.board.city_owner(plot)?;
        let city = self.cities.get(cid)?;
        (city.plot == plot).then_some((cid, city))
    }

    pub fn world_mut<'a>(&'a mut self, runtime: &'a mut crate::SimRuntime) -> WorldMut<'a> {
        WorldMut::new(self, runtime)
    }
}
