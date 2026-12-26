//! Public command and event types with the internal validated execution plan.

use crate::combat::CombatError;
use crate::movement::MoveError;
use crate::{CaptureDisposition, combat, economy, movement};
use c6_core::{
    BeliefId, CityId, CivicKind, GovernmentKind, ImprovementKind, PlayerId, PlotId, PolicyKind,
    PromotionKind, TechKind, UnitId, UnitKind,
};
use c6_rules::{AttackMode, GovernorKind};
use c6_state::{CitizenFocus, ProductionItem, ProductionOrder};
use serde::{Deserialize, Serialize};

/// Unified command surface — no arbitrary split between `Command` and `SystemCommand`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    DeliverScoutReport {
        scout: UnitId,
    },
    AdvanceExpedition {
        tribe: c6_core::TribeId,
    },
    ReturnRaid {
        tribe: c6_core::TribeId,
    },
    MusterRaid {
        tribe: c6_core::TribeId,
        recruits: Vec<UnitId>,
    },
    CreatePark {
        naturalist: UnitId,
        north: PlotId,
    },
    MergeUnits {
        primary: UnitId,
        reinforcement: UnitId,
    },
    GreatPerson(crate::progression::great_people::Order),
    ChooseDedication {
        dedication: c6_rules::Dedication,
    },
    QueueProduction {
        city: CityId,
        item: ProductionItem,
    },
    MoveProduction {
        city: CityId,
        from: usize,
        to: usize,
    },
    CancelProduction {
        city: CityId,
        index: usize,
    },
    Escort {
        guard: UnitId,
        charge: UnitId,
    },
    BreakEscort {
        unit: UnitId,
    },
    SwapUnits {
        first: UnitId,
        second: UnitId,
    },
    RepairRoute {
        unit: UnitId,
    },
    BuilderAction {
        builder: UnitId,
        action: crate::BuilderAction,
    },
    ResolveCapture {
        city: CityId,
        disposition: CaptureDisposition,
    },
    BuildTunnel {
        engineer: UnitId,
        mountain: PlotId,
    },
    CrossTunnel {
        unit: UnitId,
        to: PlotId,
    },
    MoveUnit {
        unit: UnitId,
        to: PlotId,
    },
    MoveTo {
        unit: UnitId,
        destination: PlotId,
    },
    /// A MoveTo with an optional precomputed leg. Every edge is validated
    /// against live state before crossing a friendly stack or tunnel.
    MoveVia {
        unit: UnitId,
        via: Vec<PlotId>,
        destination: PlotId,
    },
    Attack {
        attacker: UnitId,
        mode: AttackMode,
        plot: PlotId,
    },
    DistrictStrike {
        district: c6_core::DistrictId,
        target: UnitId,
    },
    CityStrike {
        city: CityId,
        target: UnitId,
    },
    FoundCity {
        settler: UnitId,
        name: String,
    },
    ImproveTile {
        builder: UnitId,
        improvement: ImprovementKind,
    },
    FortifyUnit {
        unit: UnitId,
    },
    SkipUnit {
        unit: UnitId,
    },
    NameBand {
        unit: UnitId,
        name: String,
    },
    PerformConcert {
        unit: UnitId,
    },
    PromoteUnit {
        unit: UnitId,
        promotion: PromotionKind,
    },
    UpgradeUnit {
        unit: UnitId,
    },
    CondemnHeretic {
        unit: UnitId,
    },
    PlunderTradeRoute {
        unit: UnitId,
    },
    Pillage {
        unit: UnitId,
    },
    EstablishTradeRoute {
        trader: UnitId,
        destination: CityId,
    },
    LaunchInquisition {
        apostle: UnitId,
    },
    RemoveHeresy {
        inquisitor: UnitId,
    },
    EvangelizeBelief {
        apostle: UnitId,
        belief: BeliefId,
    },
    FoundPantheon {
        belief: BeliefId,
    },
    FoundReligion {
        prophet: UnitId,
        /// The second founding choice can be Founder, Worship or Enhancer.
        /// Preserve the original command field name for recorded games.
        founder_belief: BeliefId,
        follower_belief: BeliefId,
    },
    PurchaseBuildingFaith {
        city: CityId,
        building: c6_core::BuildingKind,
    },
    PurchaseFaith {
        city: CityId,
        unit: UnitKind,
    },
    SpreadReligion {
        unit: UnitId,
    },
    PromoteGovernor {
        promotion: c6_rules::GovernorPromotion,
    },
    AssignGovernor {
        governor: GovernorKind,
        city: CityId,
    },
    SetProduction {
        city: CityId,
        item: ProductionItem,
    },
    PurchasePlot {
        city: CityId,
        plot: PlotId,
    },
    PurchaseGold {
        city: CityId,
        item: ProductionItem,
    },
    SetCitizenFocus {
        city: CityId,
        focus: CitizenFocus,
    },
    ChooseTech {
        tech: TechKind,
    },
    ChooseCivic {
        civic: CivicKind,
    },
    SetGovernment {
        government: GovernmentKind,
    },
    SetPolicies {
        policies: Vec<PolicyKind>,
    },
    Launch(crate::combat::weapons::Strike),
    Air(crate::combat::air::Order),
    Espionage(crate::espionage::Order),
    GreatWork(crate::progression::works::Order),
    Vote(c6_state::congress::Vote),
    Deal(crate::diplomacy::deals::Order),
    DeclareWar {
        target: PlayerId,
    },
    MakePeace {
        target: PlayerId,
    },
    Levy {
        city_state: PlayerId,
    },
    SendEnvoy {
        city_state: PlayerId,
    },
    EndTurn,
    ActivateGreatPerson {
        unit: UnitId,
    },
    /// Transfer an eligible unit between cities or to a naval district.
    TransferToCity {
        unit: UnitId,
        to: PlotId,
    },
    CoastalRaid {
        unit: UnitId,
        plot: PlotId,
    },
    Denounce {
        target: PlayerId,
    },
    DeclareWarWithCause {
        target: PlayerId,
        cause: c6_state::diplomacy::WarCause,
    },
    RequestConversionPromise {
        target: PlayerId,
    },
    AnswerConversionPromise {
        requester: PlayerId,
        accept: bool,
    },
    ExtractArtifact {
        unit: UnitId,
    },
    ChooseArtifactPlayer {
        player: PlayerId,
    },
    RequestPromise {
        target: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
    },
    AnswerPromise {
        requester: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
        accept: bool,
    },
    Jump {
        unit: UnitId,
        to: PlotId,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Obligation {
    EscapeSpy(u16),
    Vote(c6_state::congress::Issue),
    ClaimGreatPerson(c6_rules::great_people::IndividualId),
    ChooseDedication,
    ResolveCapture(CityId),
    ChooseTech,
    ChooseCivic,
    ChooseProduction(CityId),
    ChooseArtifactPlayer(UnitId),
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
    ClimatePhaseChanged {
        phase: u8,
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
    CampCleared {
        player: PlayerId,
        plot: PlotId,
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
    ArtifactExtracted {
        unit: UnitId,
        artifact: c6_state::archaeology::Artifact,
    },
    ArtifactPlaced {
        work: c6_state::works::Work,
    },
    UnitUpgraded {
        previous: UnitId,
        replacement: UnitId,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandReport {
    pub events: Vec<GameEvent>,
}

/// Prepared infallible execution plan built during validation against `&GameState`.
pub(super) enum Plan {
    ActivateGreatPerson(crate::progression::great_people::actions::Activation),
    DeliverScoutReport(c6_core::TribeId),
    AdvanceExpedition(c6_core::TribeId, c6_state::ExpeditionProgress),
    ReturnRaid(c6_core::TribeId),
    MusterRaid(c6_core::TribeId, [u8; 4], Vec<UnitId>),
    CreatePark(UnitId, c6_state::works::Park),
    Launch(crate::combat::weapons::Strike),
    Air(crate::combat::air::Plan),
    Jump(crate::movement::StepPlan),
    Merge(combat::formations::Merge),
    GreatPerson(crate::progression::great_people::Order),
    ChooseDedication(c6_rules::Dedication),
    EditQueue {
        city: CityId,
        from: usize,
        to: Option<usize>,
    },
    Escort(UnitId, Option<UnitId>),
    Swap([movement::StepPlan; 2]),
    RepairRoute(UnitId, PlotId),
    BuilderAction(economy::actions::BuilderPlan),
    ResolveCapture(CityId, CaptureDisposition),
    Move(movement::StepPlan),
    Transfer(movement::transfer::Transfer),
    MoveTo {
        unit: UnitId,
        destination: PlotId,
        steps: Vec<c6_state::game::Waypoint>,
    },
    Attack(combat::AttackPlan),
    Strike(combat::strikes::StrikePlan),
    FoundCity {
        settler: UnitId,
        plot: PlotId,
        name: String,
    },
    ImproveTile {
        builder: UnitId,
        plot: PlotId,
        improvement: ImprovementKind,
    },
    Fortify(UnitId),
    Skip(UnitId),
    NameBand(UnitId, String),
    PerformConcert(crate::progression::concerts::Concert),
    Promote {
        unit: UnitId,
        promotion: PromotionKind,
    },
    Upgrade(economy::actions::UpgradePlan),
    Occupation(UnitId, combat::occupation::Action),
    Pillage(economy::actions::PillagePlan),
    CoastalRaid(economy::coastal_raid::Plan),
    ExtractArtifact(UnitId, c6_state::archaeology::Record),
    ChooseArtifactPlayer(PlayerId),
    EstablishTradeRoute(c6_state::TradeRoute),
    LaunchInquisition(UnitId, u8),
    Evangelize(UnitId, BeliefId, c6_core::ReligionId),
    FoundPantheon(BeliefId),
    FoundReligion {
        prophet: UnitId,
        holy_city: CityId,
        founder_belief: BeliefId,
        follower_belief: BeliefId,
    },
    PurchaseBuildingFaith {
        city: CityId,
        building: c6_core::BuildingKind,
        cost: i64,
    },
    PurchaseFaith {
        city: CityId,
        unit: UnitKind,
        cost: i64,
    },
    SpreadReligion {
        unit: UnitId,
        city: CityId,
        religion: c6_core::ReligionId,
    },
    PromoteGovernor {
        promotion: c6_rules::GovernorPromotion,
    },
    AssignGovernor {
        governor: GovernorKind,
        city: CityId,
    },
    SetProduction {
        city: CityId,
        order: ProductionOrder,
        append: bool,
    },
    PurchasePlot {
        city: CityId,
        plot: PlotId,
        cost: i64,
    },
    PurchaseGold {
        city: CityId,
        item: ProductionItem,
        cost: i64,
    },
    SetCitizenFocus {
        city: CityId,
        focus: CitizenFocus,
    },
    ChooseTech(TechKind),
    ChooseCivic(CivicKind),
    SetGovernment(GovernmentKind),
    SetPolicies(Vec<PolicyKind>),
    Espionage(crate::espionage::Order),
    GreatWork(crate::progression::works::Order),
    Vote(c6_state::congress::Vote),
    Deal(crate::diplomacy::deals::Plan),
    DeclareWar(PlayerId, c6_state::diplomacy::WarCause),
    Denounce(PlayerId),
    RequestPromise(PlayerId, c6_state::diplomacy::PromiseKind),
    AnswerPromise(PlayerId, c6_state::diplomacy::PromiseKind, bool),
    MakePeace(PlayerId),
    Levy(PlayerId, i64),
    SendEnvoy(PlayerId),
    EndTurn,
}
