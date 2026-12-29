//! Public actions, reports and internal plans.
use super::{
    CityOrder, CombatOrder, CultureOrder, DiplomacyOrder, MovementOrder, ProgressionOrder,
    RaidOrder, ReligionOrder, UnitOrder,
};
use crate::CaptureDisposition;
use crate::combat::CombatError;
use crate::movement::MoveError;
use c6_core::{CityId, CivicKind, PlayerId, PlotId, TechKind, UnitId};
use c6_state::ProductionItem;
use serde::{Deserialize, Serialize};

impl Command {
    /// ActivateGreatPerson and FoundReligion report the individual before
    /// applying any effects. Both publication commands use that same path.
    pub(super) fn activation_report(&self, state: &c6_state::GameState) -> Option<GameEvent> {
        let unit = match *self {
            Self::Unit(UnitOrder::ActivateGreatPerson { unit })
            | Self::GreatWork(crate::progression::works::Order::Create { creator: unit, .. })
            | Self::Religion(
                ReligionOrder::ActivateProphet { prophet: unit }
                | ReligionOrder::FoundReligion { prophet: unit, .. }
                | ReligionOrder::FoundReligionAs { prophet: unit, .. },
            ) => unit,
            _ => return None,
        };
        let person = state.great_people().individual(unit)?;
        Some(GameEvent::GreatPersonActivated {
            unit,
            class: person.definition()?.class,
            person,
        })
    }

    /// The stock request builder defaults to replacement. Only operations
    /// pass through this path. Unit commands such as renaming and promoting
    /// have their own interruption rules.
    pub(super) fn operation_issuer(&self) -> Option<UnitId> {
        use crate::combat::{
            air::Order as Air,
            weapons::{Launcher, Strike},
        };
        use {
            CombatOrder as C, CultureOrder as K, MovementOrder as M, ReligionOrder as R,
            UnitOrder as U,
        };
        Some(match *self {
            Self::Movement(
                M::MoveTo { unit, .. }
                | M::AttackMove { unit, .. }
                | M::MoveVia { unit, .. }
                | M::MoveToUnit { unit, .. }
                | M::WaitFor { unit, .. }
                | M::AutomateExplore { unit }
                | M::Sleep { unit }
                | M::Alert { unit }
                | M::RestRepair { unit }
                | M::FortifyUnit { unit }
                | M::FortifyUntilHealed { unit }
                | M::SkipUnit { unit },
            ) => unit,
            Self::Unit(
                U::RepairRoute { unit }
                | U::BuildRoute { engineer: unit }
                | U::BuildTunnel { engineer: unit, .. }
                | U::BuilderAction { builder: unit, .. }
                | U::ImproveTile { builder: unit, .. }
                | U::ImproveAdjacent { builder: unit, .. }
                | U::EstablishTradeRoute { trader: unit, .. }
                | U::FoundCity { settler: unit, .. },
            ) => unit,
            Self::Religion(
                R::ConvertBarbarians { unit }
                | R::ReligiousHeal { unit }
                | R::SpreadReligion { unit }
                | R::LaunchInquisition { apostle: unit }
                | R::Evangelize { apostle: unit }
                | R::EvangelizeBelief { apostle: unit, .. }
                | R::RemoveHeresy { inquisitor: unit }
                | R::ActivateProphet { prophet: unit }
                | R::FoundReligionAs { prophet: unit, .. }
                | R::FoundReligion { prophet: unit, .. },
            ) => unit,
            Self::Culture(
                K::CreatePark {
                    naturalist: unit, ..
                }
                | K::PerformConcert { unit }
                | K::ExtractArtifact { unit },
            ) => unit,
            Self::Combat(
                C::RangeAttack { attacker: unit, .. }
                | C::AirAttack { attacker: unit, .. }
                | C::RaidClan { unit }
                | C::DisperseClan { unit }
                | C::Pillage { unit }
                | C::PillageRoute { unit }
                | C::CoastalRaid { unit, .. },
            ) => unit,
            Self::Launch(Strike {
                launcher: Launcher::Unit(unit),
                ..
            }) => unit,
            Self::Air(Air::Rebase { unit, .. } | Air::Patrol { unit, .. }) => unit,
            _ => return None,
        })
    }
}

/// Player and NPC actions share the same validation and execution path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Movement(MovementOrder),
    Combat(CombatOrder),
    Unit(UnitOrder),
    City(CityOrder),
    Progression(ProgressionOrder),
    Religion(ReligionOrder),
    Culture(CultureOrder),
    Diplomacy(DiplomacyOrder),
    Raid(RaidOrder),
    GreatPerson(crate::progression::great_people::Order),
    Launch(crate::combat::weapons::Strike),
    Air(crate::combat::air::Order),
    Espionage(crate::espionage::Order),
    GreatWork(crate::progression::works::Order),
    /// Convenience action that submits and ends the segment on the last issue.
    Vote(c6_state::congress::Vote),
    Congress(crate::CongressOrder),
    Deal(crate::diplomacy::deals::Order),
    EndTurn,
    OneMoreTurn,
    /// UserForced turn request. Active Congress and combat captures still
    /// have to be resolved in their respective sessions.
    ForceEndTurn,
    ConsiderGovernors,
    ConsiderEnvoys,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Obligation {
    AnswerFirstMeeting(PlayerId),
    EscapeSpy(u16),
    Vote(c6_state::congress::Issue),
    SubmitCongress,
    ClaimGreatPerson(c6_rules::great_people::IndividualId),
    ChooseDedication,
    ChoosePantheon,
    ChooseReligion,
    ChooseBelief,
    ResolveCapture(CityId),
    ChooseTech,
    ChooseCivic,
    ConsiderGovernment,
    ChoosePolicies,
    ChooseProduction(CityId),
    ChooseArtifactPlayer(UnitId),
    /// This pair must finish its session before either participant ends
    /// the turn. The responder may be off turn.
    DiplomaticSession {
        responder: PlayerId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandError {
    GameFinished,
    NotActivePlayer,
    PlayerEliminated,
    PendingObligation(Obligation),
    Move(String),
    Combat(String),
    Rule(String),
}

impl From<MoveError> for CommandError {
    fn from(e: MoveError) -> Self {
        Self::Move(format!("{e:?}"))
    }
}

impl From<CombatError> for CommandError {
    fn from(e: CombatError) -> Self {
        Self::Combat(format!("{e:?}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameEvent {
    Disaster(c6_state::disasters::Occurrence),
    DisasterNotice(crate::DisasterNotice),
    FloodNotice {
        recipient: PlayerId,
        event: c6_state::disasters::Occurrence,
        prevention: Option<PlotId>,
    },
    FloodAvoided {
        recipient: PlayerId,
        plot: PlotId,
        owner: PlayerId,
        severity: c6_rules::disasters::Severity,
    },
    /// Revealed storm or drought. History identifies the name and onset.
    /// Losses and fertility cover this turn only. Dissipation has no forecast.
    WeatherNotice {
        recipient: PlayerId,
        history: usize,
        event: c6_state::disasters::Occurrence,
    },
    /// Ordered steps during one turn, including returns to earlier centers.
    StormMoved {
        storm: usize,
        steps: Vec<PlotId>,
        endpoint: PlotId,
    },
    /// One report per protected city at the first flooding of an elevation.
    /// Only the owner's first such report earns a historic moment.
    CoastalFloodMitigated {
        player: PlayerId,
        city: CityId,
        center: PlotId,
        lowland: c6_state::climate::Lowland,
        era_score: u32,
    },
    ClimatePhaseChanged {
        phase: u8,
    },
    GreatPersonActivated {
        unit: UnitId,
        class: c6_rules::GreatPersonClass,
        person: c6_rules::great_people::IndividualId,
    },
    ConcertPerformed {
        unit: UnitId,
        plot: PlotId,
        stars: u8,
        tourism: i32,
        retired: bool,
    },
    HereticCondemned {
        unit: UnitId,
        victim: UnitId,
        religion: c6_core::ReligionId,
        favor: i32,
    },
    TraderPlundered {
        unit: UnitId,
        trader: UnitId,
        gold: i32,
    },
    ExpeditionAdvanced {
        player: PlayerId,
        distance: u16,
        speed: u16,
    },
    UnitsMerged {
        primary: UnitId,
        reinforcement: UnitId,
        formation: c6_rules::MilitaryFormation,
    },
    AgeStarted {
        player: PlayerId,
        age: c6_rules::Age,
        era: c6_rules::Era,
    },
    CaptureResolved {
        city: CityId,
        disposition: CaptureDisposition,
        owner: Option<PlayerId>,
    },
    CityUnpowered {
        owner: PlayerId,
        city: CityId,
        required: u16,
        supplied: u16,
    },
    CityRebelled {
        city: CityId,
        previous_owner: PlayerId,
        new_owner: PlayerId,
    },
    TurnStarted {
        turn: u32,
        player: PlayerId,
    },
    UnitMoved {
        unit: UnitId,
        from: PlotId,
        to: PlotId,
    },
    CombatResolved {
        attacker: UnitId,
        target_plot: PlotId,
        defender_damage: i32,
        /// Outer-defense roll, before clamping to the site's remaining HP.
        wall_damage: i32,
        attacker_damage: i32,
        defender_killed: bool,
        attacker_killed: bool,
        city_captured: Option<CityId>,
    },
    CityFounded {
        city: CityId,
        owner: PlayerId,
        plot: PlotId,
    },
    ProductionCompleted {
        city: CityId,
        item: ProductionItem,
    },
    EnterpriseOpportunity {
        player: PlayerId,
        resource: c6_core::ResourceKind,
        opportunity: c6_state::delta::EnterpriseOpportunity,
    },
    /// XP2's advisor compares activation extraction to unit and power demand.
    NegativeResourceRate {
        player: PlayerId,
        resource: c6_core::ResourceKind,
    },
    /// One positive climate payment, before unit weighting or discounts.
    ResourceConsumed {
        player: PlayerId,
        resource: c6_core::ResourceKind,
        amount: i32,
    },
    ResourceDiscovered {
        player: PlayerId,
        plot: PlotId,
        resource: c6_core::ResourceKind,
    },
    /// Owner's Eureka or Inspiration, before its progress is applied.
    ResearchBoosted {
        player: PlayerId,
        reward: c6_rules::boosts::Reward,
        progress_before: i32,
    },
    TechCompleted {
        player: PlayerId,
        tech: TechKind,
    },
    CivicCompleted {
        player: PlayerId,
        civic: CivicKind,
    },
    Bankruptcy {
        player: PlayerId,
        deficit: i64,
        amenity_loss: u16,
    },
    UnitDisbanded {
        player: PlayerId,
        unit: UnitId,
    },
    DeviceLaunched {
        player: PlayerId,
        strike: crate::combat::weapons::Strike,
        intercepted: bool,
    },
    SpyEscapeRequired {
        player: PlayerId,
        spy: u16,
        city: CityId,
        mission: c6_state::espionage::Mission,
        success: bool,
    },
    SpyMissionResolved {
        player: PlayerId,
        spy: u16,
        city: CityId,
        mission: c6_state::espionage::Mission,
        outcome: crate::espionage::Outcome,
    },
    CongressOpened,
    EmergencyProposed {
        proposer: PlayerId,
        key: c6_state::congress::EmergencyKey,
    },
    EmergencyVote {
        key: c6_state::congress::EmergencyKey,
        passed: bool,
    },
    EmergencyStarted(c6_state::congress::EmergencyKey),
    EmergencyCompleted(c6_state::congress::EmergencyKey),
    ResolutionPassed(c6_state::congress::Resolution),
    CompetitionVote {
        kind: c6_rules::CompetitionKind,
        passed: bool,
    },
    CompetitionStarted(c6_rules::CompetitionKind),
    CompetitionCompleted(c6_rules::CompetitionKind),
    DealChanged {
        from: PlayerId,
        to: PlayerId,
        status: crate::diplomacy::deals::Status,
    },
    MissionOffered {
        sender: PlayerId,
        host: PlayerId,
        mission: c6_state::diplomacy::DiplomaticMission,
    },
    MissionResolved {
        sender: PlayerId,
        host: PlayerId,
        mission: c6_state::diplomacy::DiplomaticMission,
        established: bool,
    },
    Denounced {
        actor: PlayerId,
        target: PlayerId,
    },
    ConversionPromiseRequested {
        requester: PlayerId,
        target: PlayerId,
    },
    ConversionPromiseAnswered {
        requester: PlayerId,
        target: PlayerId,
        accepted: bool,
    },
    ConversionPromiseBroken {
        requester: PlayerId,
        target: PlayerId,
    },
    PromiseRequested {
        requester: PlayerId,
        target: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
    },
    PromiseAnswered {
        requester: PlayerId,
        target: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
        accepted: bool,
    },
    PromiseBroken {
        requester: PlayerId,
        target: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
    },
    PromiseKept {
        requester: PlayerId,
        target: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
    },
    PromiseRepeated {
        requester: PlayerId,
        target: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
    },
    WarDeclared {
        aggressor: PlayerId,
        target: PlayerId,
    },
    CitySettled {
        term: c6_state::diplomacy::CityTerm,
        former_owner: PlayerId,
    },
    PeaceMade {
        a: PlayerId,
        b: PlayerId,
    },
    PlayerEliminated {
        player: PlayerId,
    },
    /// Private notice for a living major who already revealed this plot.
    NewBarbarianCamp {
        player: PlayerId,
        plot: PlotId,
    },
    CampCleared {
        player: PlayerId,
        plot: PlotId,
    },
    /// Only published to the command issuer for their own village.
    VillageReward(c6_state::delta::VillageReward),
    CityPlot(c6_state::delta::CityPlotReport),
    CityPopulation(c6_state::delta::CityPopulationReport),
    CityReligion(c6_state::delta::CityReligionReport),
    CityGrowth(c6_state::delta::GrowthReport),
    /// Private warning on entering loss or crossing the quarter mark.
    CityLosingLoyalty {
        player: PlayerId,
        city: CityId,
    },
    /// Private activation notice when more routes can be dispatched.
    TradeRouteAvailable {
        player: PlayerId,
    },
    TradingPostCreated(c6_state::delta::TradingPostReport),
    WonderNotice(c6_state::delta::WonderReport),
    Builder(c6_state::delta::BuilderReport),
    Government {
        player: PlayerId,
        event: c6_state::delta::GovernmentEvent,
    },
    VillageClaimed {
        player: PlayerId,
        plot: PlotId,
    },
    VictoryAchieved {
        winner: PlayerId,
        kind: c6_state::VictoryKind,
        turn: u32,
    },
    /// Owner notification. The next attribution uses the current unit slots,
    /// independent of which extraction prompted the notification.
    ArtifactChoiceRequired {
        player: PlayerId,
    },
    ArtifactExtracted {
        unit: UnitId,
        artifact: c6_state::archaeology::Artifact,
    },
    /// The creator may retire immediately after this placement.
    GreatWorkCreated {
        work: c6_state::works::Work,
    },
    /// The work carries its new slot. A swap reports the displaced work first.
    GreatWorkMoved {
        from: c6_state::works::Slot,
        work: c6_state::works::Work,
    },
    ArtifactPlaced {
        work: c6_state::works::Work,
    },
    UnitUpgraded {
        previous: UnitId,
        replacement: UnitId,
    },
    TimeDefeat {
        turn: u32,
    },
    ExtendedPlay {
        player: PlayerId,
    },
    MeteorClaimed {
        player: PlayerId,
        plot: PlotId,
    },
    EraCountdownStarted {
        transition_turn: u32,
    },
    DedicationStarted {
        player: PlayerId,
        dedication: c6_rules::Dedication,
    },
    DedicationEnded {
        player: PlayerId,
        dedication: c6_rules::Dedication,
    },
    /// None denotes a historic moment. Total is cumulative after this award.
    EraScoreAwarded {
        player: PlayerId,
        points: u32,
        total: u32,
        dedication: Option<c6_rules::Dedication>,
    },
    SpyDisbanded {
        player: PlayerId,
        spy: u16,
    },
    TechSelected {
        player: PlayerId,
        tech: Option<TechKind>,
    },
    CivicSelected {
        player: PlayerId,
        civic: Option<CivicKind>,
    },
    TechQueueChanged {
        player: PlayerId,
    },
    CivicQueueChanged {
        player: PlayerId,
    },
    GovernorChanged {
        player: PlayerId,
        event: c6_state::governors::GovernorEvent,
    },
    /// Activation credit including carried production and item multipliers.
    /// Both amounts are in 1/6400 production. Progress includes this
    /// credit before a completion clears the account and caps overflow.
    ProductionCredited {
        city: CityId,
        item: ProductionItem,
        added: i64,
        progress: i64,
        cost_hundredths: i32,
    },
    VolcanoActivityNotice {
        recipient: PlayerId,
        plot: PlotId,
        active: bool,
    },
    EruptionNotice {
        recipient: PlayerId,
        /// The first revealed rim can differ from the historical origin.
        anchor: PlotId,
        event: c6_state::disasters::Occurrence,
    },
    /// Sent to both players on gaining dominance over a rival.
    CulturalDominanceNotice {
        recipient: PlayerId,
        dominant: PlayerId,
        rival: PlayerId,
    },
    /// Repeated during each qualifying culture step, including at zero.
    CultureVictorySoon {
        recipient: PlayerId,
        contender: PlayerId,
        turns: u32,
    },
    /// Net change since the owner's previous Congress activation.
    DiplomaticVictoryPointsChanged {
        player: PlayerId,
        change: i32,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandReport {
    pub events: Vec<GameEvent>,
}

/// Prepared infallible execution plan built during validation against `&GameState`.
pub(super) enum Plan {
    Movement(super::domains::movement::Plan),
    Combat(super::domains::combat::Plan),
    Unit(super::domains::unit::Plan),
    City(super::domains::city::Plan),
    Progression(super::domains::progression::Plan),
    Religion(super::domains::religion::Plan),
    Culture(super::domains::culture::Plan),
    Diplomacy(super::domains::diplomacy::Plan),
    Raid(super::domains::raid::Plan),
    Launch(crate::combat::weapons::Strike),
    Air(crate::combat::air::Plan),
    GreatPerson(crate::progression::great_people::Order),
    Espionage(crate::espionage::Order),
    GreatWork(crate::progression::works::Order),
    Vote(c6_state::congress::Vote),
    Congress(crate::diplomacy::congress::operations::Operation),
    EndCongress,
    Deal(crate::diplomacy::deals::Plan),
    EndTurn { forced: bool },
    OneMoreTurn,
    ConsiderGovernors,
    ConsiderEnvoys,
}
