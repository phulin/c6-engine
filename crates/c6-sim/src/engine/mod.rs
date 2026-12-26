//! Core simulation orchestrator: unified `Command` dispatch (prepare -> apply),
//! single-timing `EventBus`, delta-driven `SimRuntime` synchronization, and
//! Civ VI turn/activation settlement.

use crate::CaptureDisposition;
use crate::{
    combat::{self, CombatError, CombatOutcome},
    diplomacy, economy, lifecycle,
    modifiers::{self, EvalContext},
    movement::{self, MoveError},
    progression,
    runtime::SimRuntime,
    visibility,
    world::{MatchConfig, generate_game},
};
use c6_core::{
    BeliefId, CityId, CivicKind, EntityId, GovernmentKind, ImprovementKind, MovementPoints,
    PlayerId, PlotId, PolicyKind, PromotionKind, TechKind, UnitId, UnitKind, Yields,
};
use c6_rules::{AttackMode, Channel, CompiledRules, Domain, GovernorKind, StockIds, TargetKind, stock_rules};
use c6_state::{
    CitizenFocus, DeltaLog, DirtyMask, GameState, Phase, PlayerKind, ProductionItem,
    ProductionOrder, StandingOrder, Unit,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Unified command surface — no arbitrary split between `Command` and `SystemCommand`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    ChooseDedication { dedication: c6_rules::Dedication },
    QueueProduction { city: CityId, item: ProductionItem },
    MoveProduction { city: CityId, from: usize, to: usize },
    CancelProduction { city: CityId, index: usize },
    SwapUnits { first: UnitId, second: UnitId },
    BuilderAction { builder: UnitId, action: crate::BuilderAction },
    ResolveCapture {
        city: CityId,
        disposition: CaptureDisposition,
    },
    MoveUnit {
        unit: UnitId,
        to: PlotId,
    },
    MoveTo {
        unit: UnitId,
        destination: PlotId,
    },
    Attack {
        attacker: UnitId,
        mode: AttackMode,
        plot: PlotId,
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
    PromoteUnit {
        unit: UnitId,
        promotion: PromotionKind,
    },
    UpgradeUnit {
        unit: UnitId,
    },
    Pillage {
        unit: UnitId,
    },
    EstablishTradeRoute {
        trader: UnitId,
        destination: CityId,
    },
    FoundPantheon {
        belief: BeliefId,
    },
    FoundReligion {
        prophet: UnitId,
        founder_belief: BeliefId,
        follower_belief: BeliefId,
    },
    PurchaseFaith {
        city: CityId,
        unit: UnitKind,
    },
    SpreadReligion {
        unit: UnitId,
    },
    AssignGovernor {
        governor: GovernorKind,
        city: CityId,
    },
    SetProduction {
        city: CityId,
        item: ProductionItem,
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
    DeclareWar {
        target: PlayerId,
    },
    MakePeace {
        target: PlayerId,
    },
    SendEnvoy {
        city_state: PlayerId,
    },
    EndTurn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Obligation {
    ChooseDedication,
    ResolveCapture(CityId),
    ChooseTech,
    ChooseCivic,
    ChooseProduction(CityId),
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
    AgeStarted { player: PlayerId, age: c6_rules::Age, era: c6_rules::Era },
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
    WarDeclared {
        aggressor: PlayerId,
        target: PlayerId,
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
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandReport {
    pub events: Vec<GameEvent>,
}

/// Prepared infallible execution plan built during validation against `&GameState`.
enum Plan {
    ChooseDedication(c6_rules::Dedication),
    EditQueue { city: CityId, from: usize, to: Option<usize> },
    Swap([movement::StepPlan; 2]),
    BuilderAction(economy::actions::BuilderPlan),
    ResolveCapture(CityId, CaptureDisposition),
    Move(movement::StepPlan),
    MoveTo {
        unit: UnitId,
        destination: PlotId,
    },
    Attack(combat::AttackPlan),
    CityStrike {
        city: CityId,
        target: UnitId,
    },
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
    Promote {
        unit: UnitId,
        promotion: PromotionKind,
    },
    Upgrade(economy::actions::UpgradePlan),
    Pillage(economy::actions::PillagePlan),
    EstablishTradeRoute {
        trader: UnitId,
        origin: CityId,
        destination: CityId,
    },
    FoundPantheon(BeliefId),
    FoundReligion {
        prophet: UnitId,
        holy_city: CityId,
        founder_belief: BeliefId,
        follower_belief: BeliefId,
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
    AssignGovernor {
        governor: GovernorKind,
        city: CityId,
    },
    SetProduction {
        city: CityId,
        order: ProductionOrder,
        append: bool,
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
    DeclareWar(PlayerId),
    MakePeace(PlayerId),
    SendEnvoy(PlayerId),
    EndTurn,
}

/// High-throughput simulation host owning immutable `CompiledRules`, pure serializable
/// `GameState`, and non-serializable derived `SimRuntime`.
pub struct Simulator {
    rules: Arc<CompiledRules>,
    stock_ids: StockIds,
    state: GameState,
    runtime: SimRuntime,
    deltas: DeltaLog,
    verify_runtime: bool,
}

impl Simulator {
    pub fn new_stock(cfg: MatchConfig) -> Self {
        let (rules, stock_ids) = stock_rules();
        let state = generate_game(rules, stock_ids, cfg);
        let mut sim = Self::from_parts(Arc::clone(rules), stock_ids, state);
        sim.initialize_match();
        sim
    }

    pub fn from_parts(rules: Arc<CompiledRules>, stock_ids: StockIds, state: GameState) -> Self {
        let runtime = SimRuntime::rebuild(&state);
        Self {
            rules,
            stock_ids,
            state,
            runtime,
            deltas: DeltaLog::new(),
            verify_runtime: false,
        }
    }

    pub fn from_snapshot(mut state: GameState) -> Self {
        let (rules, stock_ids) = stock_rules();
        state.world_mut(&mut DeltaLog::new()).extend_catalog(rules);
        Self::from_parts(Arc::clone(rules), stock_ids, state)
    }

    pub fn with_runtime_verification(mut self, enabled: bool) -> Self {
        self.verify_runtime = enabled;
        self
    }

    #[inline]
    pub fn rules(&self) -> &CompiledRules {
        &self.rules
    }

    #[inline]
    pub fn stock_ids(&self) -> StockIds {
        self.stock_ids
    }

    #[inline]
    pub fn state(&self) -> &GameState {
        &self.state
    }

    #[inline]
    pub fn runtime(&self) -> &SimRuntime {
        &self.runtime
    }

    #[inline]
    pub fn runtime_mut(&mut self) -> &mut SimRuntime {
        &mut self.runtime
    }

    /// Snapshot the pure authoritative `GameState` (zero runtime state leaked).
    pub fn snapshot(&self) -> GameState {
        self.state.clone()
    }

    /// Initial visibility publication and first player's activation.
    fn initialize_match(&mut self) {
        self.deltas.clear();
        {
            let mut world = self.state.world_mut(&mut self.deltas);
            visibility::refresh_all(&self.rules, &mut world, &mut self.runtime);
        }
        self.runtime.sync_spatial(&self.state, &mut self.deltas);
        self.deltas.clear();

        let first = self.state.active_player();
        let mut events = Vec::new();
        self.begin_activation(first, &mut events);
    }

    /// Capture decisions take precedence over all other obligations.
    pub fn obligations(&self, actor: PlayerId) -> Vec<Obligation> {
        let Some(p) = self.state.players().get(actor) else {
            return Vec::new();
        };
        if let Some(capture) = self.state.pending_capture()
            && self.state.active_player() == actor {
            return vec![Obligation::ResolveCapture(capture.city)];
        }
        if !p.alive || p.kind != PlayerKind::Major {
            return Vec::new();
        }
        let mut out = Vec::new();
        if p.dedication_choices > 0 {
            out.push(Obligation::ChooseDedication);
        }
        if !p.cities.is_empty() {
            if p.current_tech.is_none()
                && self
                    .rules
                    .techs
                    .iter()
                    .any(|t| progression::can_research_tech(&self.rules, &self.state, actor, t.kind))
            {
                out.push(Obligation::ChooseTech);
            }
            if p.current_civic.is_none()
                && self
                    .rules
                    .civics
                    .iter()
                    .any(|c| progression::can_research_civic(&self.rules, &self.state, actor, c.kind))
            {
                out.push(Obligation::ChooseCivic);
            }
            for &cid in &p.cities {
                if self
                    .state
                    .cities()
                    .get(cid)
                    .is_some_and(|c| c.queue.is_empty())
                {
                    out.push(Obligation::ChooseProduction(cid));
                }
            }
        }
        out
    }

    /// Validate `command` against `&GameState` without mutating anything.
    pub fn validate(&self, actor: PlayerId, command: &Command) -> Result<(), CommandError> {
        self.prepare(actor, command).map(|_| ())
    }

    /// Atomically validate, apply, settle events, reconcile invariants, sync `SimRuntime`,
    /// and check victory. Guaranteed zero state mutation on `Err`.
    pub fn execute(&mut self, actor: PlayerId, command: Command) -> Result<CommandReport, CommandError> {
        let plan = self.prepare(actor, &command)?;
        self.deltas.clear();
        let mut events = Vec::with_capacity(4);

        match plan {
            Plan::ChooseDedication(d) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_age(actor, |p| {
                    p.dedications.insert(d as usize);
                    p.dedication_choices -= 1;
                });
            }
            Plan::Swap(steps) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                for step in steps {
                    movement::move_and_spend(&mut world, step);
                    world.edit_unit(step.unit, |u| u.standing_order = StandingOrder::None);
                    events.push(GameEvent::UnitMoved { unit: step.unit, from: step.from, to: step.to });
                }
            }
            Plan::BuilderAction(plan) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let city = plan.city;
                let pop = world.state().cities().get(city).unwrap().population;
                if let Some(item) = economy::actions::apply_builder_action(
                    &self.rules, &mut world, &self.runtime, actor, plan,
                ) {
                    progression::boosts::on_production_completed(
                        &self.rules, self.stock_ids, &mut world, actor, item,
                    );
                    events.push(GameEvent::ProductionCompleted { city, item });
                }
                let new_pop = world.state().cities().get(city).unwrap().population;
                if new_pop > pop {
                    progression::boosts::on_city_grew(
                        &self.rules, self.stock_ids, &mut world, actor, new_pop,
                    );
                }
            }
            Plan::ResolveCapture(city, disposition) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                lifecycle::ownership::resolve(&self.rules, &mut world, city, disposition);
                events.push(GameEvent::CaptureResolved {
                    city, disposition, owner: self.state.cities().get(city).map(|c| c.owner),
                });
            }
            Plan::Move(step) => {
                let outcome = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    movement::apply_step(&self.rules, &mut world, &self.runtime, step)
                };
                events.push(GameEvent::UnitMoved {
                    unit: step.unit,
                    from: step.from,
                    to: step.to,
                });
                if outcome.cleared_camp {
                    {
                        let mut world = self.state.world_mut(&mut self.deltas);
                        progression::boosts::on_camp_cleared(
                            &self.rules,
                            self.stock_ids,
                            &mut world,
                            actor,
                        );
                    }
                    events.push(GameEvent::CampCleared {
                        player: actor,
                        plot: step.to,
                    });
                }
                if outcome.claimed_village {
                    events.push(GameEvent::VillageClaimed {
                        player: actor,
                        plot: step.to,
                    });
                }
            }
            Plan::MoveTo { unit, destination } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    world.edit_unit(unit, |u| {
                        u.standing_order = StandingOrder::MoveTo {
                            destination,
                            allow_attack: false,
                        };
                    });
                }
                self.advance_unit_move_to(actor, unit, &mut events);
            }
            Plan::Attack(atk_plan) => {
                let target_was_barb = match atk_plan.target {
                    combat::CombatTarget::Unit(def_id) => self
                        .state
                        .units()
                        .get(def_id)
                        .is_some_and(|u| modifiers::is_barbarian_player(&self.state, u.owner)),
                    _ => false,
                };
                let outcome: CombatOutcome = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    combat::apply_unit_attack(&self.rules, &mut world, &self.runtime, atk_plan)
                };
                if outcome.defender_killed && target_was_barb {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    progression::boosts::on_barbarian_killed(
                        &self.rules,
                        self.stock_ids,
                        &mut world,
                        actor,
                    );
                }
                events.push(GameEvent::CombatResolved {
                    attacker: atk_plan.attacker,
                    target_plot: atk_plan.target_plot,
                    defender_damage: outcome.defender_damage,
                    attacker_damage: outcome.attacker_damage,
                    defender_killed: outcome.defender_killed,
                    attacker_killed: outcome.attacker_killed,
                    city_captured: outcome.city_captured,
                });
            }
            Plan::CityStrike { city, target } => {
                let target_plot = self.state.units().get(target).unwrap().plot;
                let outcome = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    combat::apply_city_strike(
                        &self.rules,
                        &mut world,
                        &self.runtime,
                        actor,
                        city,
                        target,
                    )
                    .expect("validated city strike")
                };
                events.push(GameEvent::CombatResolved {
                    attacker: UnitId::NONE,
                    target_plot,
                    defender_damage: outcome.defender_damage,
                    attacker_damage: 0,
                    defender_killed: outcome.defender_killed,
                    attacker_killed: false,
                    city_captured: None,
                });
            }
            Plan::FoundCity {
                settler,
                plot,
                name,
            } => {
                let city_id = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    let cid = lifecycle::apply_found_city(
                        &self.rules,
                        self.stock_ids,
                        &mut world,
                        actor,
                        settler,
                        plot,
                        name,
                    );
                    progression::boosts::on_city_founded(
                        &self.rules,
                        self.stock_ids,
                        &mut world,
                        actor,
                        plot,
                    );
                    cid
                };
                events.push(GameEvent::CityFounded {
                    city: city_id,
                    owner: actor,
                    plot,
                });
            }
            Plan::ImproveTile {
                builder,
                plot,
                improvement,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::apply_build_improvement(&mut world, builder, plot, improvement);
                progression::boosts::on_improvement_built(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    actor,
                    improvement,
                );
            }
            Plan::Fortify(unit) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| {
                    u.standing_order = StandingOrder::Fortify;
                    u.movement = MovementPoints::ZERO;
                    u.acted_this_turn = true;
                });
            }
            Plan::Skip(unit) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| {
                    u.standing_order = StandingOrder::Skip;
                    u.acted_this_turn = true;
                });
            }
            Plan::Promote { unit, promotion } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| {
                    u.promotions.insert(promotion.index());
                    u.level = u.level.saturating_add(1);
                    u.hp = (u.hp + 50).min(Unit::MAX_HP);
                    u.movement = MovementPoints::ZERO;
                    u.acted_this_turn = true;
                });
            }
            Plan::Upgrade(up) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::actions::apply_upgrade(&self.rules, &mut world, actor, up);
            }
            Plan::Pillage(pp) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::actions::apply_pillage(&self.rules, &mut world, actor, pp);
            }
            Plan::EstablishTradeRoute {
                trader,
                origin,
                destination,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::trade::apply_establish_route(
                    &self.rules,
                    &mut world,
                    &mut self.runtime,
                    actor,
                    trader,
                    origin,
                    destination,
                );
            }
            Plan::FoundPantheon(belief) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::religion::apply_found_pantheon(&mut world, actor, belief);
            }
            Plan::FoundReligion {
                prophet,
                holy_city,
                founder_belief,
                follower_belief,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::religion::apply_found_religion(
                    &mut world,
                    actor,
                    prophet,
                    holy_city,
                    founder_belief,
                    follower_belief,
                );
            }
            Plan::PurchaseFaith { city, unit, cost } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    if let Some(p) = world.player_mut(actor) {
                        p.faith -= cost;
                    }
                    economy::complete_item(
                        &self.rules,
                        &mut world,
                        &self.runtime,
                        city,
                        ProductionItem::Unit(unit),
                    );
                }
                events.push(GameEvent::ProductionCompleted {
                    city,
                    item: ProductionItem::Unit(unit),
                });
            }
            Plan::SpreadReligion {
                unit,
                city,
                religion,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::religion::apply_spread_religion(&mut world, unit, city, religion);
            }
            Plan::AssignGovernor { governor, city } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::loyalty::apply_assign_governor(&mut world, actor, governor, city);
            }
            Plan::SetProduction { city, order, append } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::queue::place_order(&self.rules, &mut world, city, order, append);
            }
            Plan::EditQueue { city, from, to } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_city(city, |c| {
                    let order = c.queue.remove(from);
                    if let Some(index) = to { c.queue.insert(index, order); }
                });
            }
            Plan::PurchaseGold { city, item, cost } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    if let Some(p) = world.player_mut(actor) {
                        p.gold -= cost;
                    }
                    economy::complete_item(&self.rules, &mut world, &self.runtime, city, item);
                }
                events.push(GameEvent::ProductionCompleted { city, item });
            }
            Plan::SetCitizenFocus { city, focus } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_city(city, |c| c.citizen_focus = focus);
                economy::reassign_citizens(&self.rules, &mut world, city);
            }
            Plan::ChooseTech(tech) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(p) = world.player_mut(actor) {
                    p.current_tech = Some(tech);
                }
            }
            Plan::ChooseCivic(civic) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(p) = world.player_mut(actor) {
                    p.current_civic = Some(civic);
                }
            }
            Plan::SetGovernment(gov) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(p) = world.player_mut(actor) {
                    p.government = gov;
                    p.active_policies.clear();
                }
                world.mark_policies_changed(actor);
            }
            Plan::SetPolicies(policies) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(p) = world.player_mut(actor) {
                    p.active_policies = policies;
                    p.policy_unlocked_this_turn = false;
                }
                world.mark_policies_changed(actor);
            }
            Plan::DeclareWar(target) => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    diplomacy::apply_declare_war(&mut world, actor, target);
                }
                events.push(GameEvent::WarDeclared {
                    aggressor: actor,
                    target,
                });
            }
            Plan::MakePeace(target) => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    diplomacy::apply_make_peace(&mut world, actor, target);
                }
                events.push(GameEvent::PeaceMade { a: actor, b: target });
            }
            Plan::SendEnvoy(cs) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::apply_send_envoy(&mut world, actor, cs);
            }
            Plan::EndTurn => {
                self.finish_activation(actor, &mut events);
                return Ok(CommandReport { events });
            }
        }

        self.settle_after_action(&mut events);
        Ok(CommandReport { events })
    }

    fn prepare(&self, actor: PlayerId, command: &Command) -> Result<Plan, CommandError> {
        if self.state.phase() == Phase::Finished || self.state.victory().is_some() {
            return Err(CommandError::GameFinished);
        }
        if self.state.active_player() != actor {
            return Err(CommandError::NotActivePlayer);
        }
        let player = self
            .state
            .players()
            .get(actor)
            .ok_or(CommandError::PlayerEliminated)?;
        if !player.alive {
            return Err(CommandError::PlayerEliminated);
        }

        if let Some(capture) = self.state.pending_capture()
            && !matches!(command, Command::ResolveCapture { .. }) {
            return Err(CommandError::PendingObligation(Obligation::ResolveCapture(capture.city)));
        }
        match command {
            Command::ChooseDedication { dedication } => {
                if !progression::ages::available(player).any(|d| d == *dedication) {
                    return Err(CommandError::Rule("dedication unavailable".into()));
                }
                Ok(Plan::ChooseDedication(*dedication))
            }
            Command::SwapUnits { first, second } => Ok(Plan::Swap(movement::prepare_swap(
                &self.rules, &self.state, &self.runtime, actor, *first, *second,
            )?)),
            Command::BuilderAction { builder, action } => {
                economy::actions::prepare_builder_action(
                    &self.rules, &self.state, actor, *builder, *action,
                ).map(Plan::BuilderAction).map_err(|m| CommandError::Rule(m.into()))
            }
            Command::ResolveCapture { city, disposition } => {
                lifecycle::ownership::validate_disposition(&self.state, actor, *city, *disposition)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::ResolveCapture(*city, *disposition))
            }
            Command::MoveUnit { unit, to } => Ok(Plan::Move(movement::prepare_step(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *unit,
                *to,
            )?)),
            Command::MoveTo { unit, destination } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor {
                    return Err(CommandError::Rule("unit not owned".into()));
                }
                if destination.index() >= self.state.board().plot_count() {
                    return Err(CommandError::Rule("invalid plot".into()));
                }
                Ok(Plan::MoveTo {
                    unit: *unit,
                    destination: *destination,
                })
            }
            Command::Attack {
                attacker,
                mode,
                plot,
            } => Ok(Plan::Attack(combat::prepare_unit_attack(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *attacker,
                *mode,
                *plot,
            )?)),
            Command::CityStrike { city, target } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or(CombatError::CityCannotStrike)?;
                if c.owner != actor || c.ranged_attack_used || c.outer_max_hp == 0 {
                    return Err(CombatError::CityCannotStrike.into());
                }
                let t = self
                    .state
                    .units()
                    .get(*target)
                    .ok_or(CombatError::NoValidTarget)?;
                if !self.state.is_at_war(actor, t.owner) {
                    return Err(CombatError::NotAtWar.into());
                }
                let dist = self.state.board().geometry().distance(c.plot, t.plot);
                if dist == 0 || dist > 2 {
                    return Err(CombatError::OutOfRange.into());
                }
                if !player.visible.contains(t.plot.index()) {
                    return Err(CombatError::NotVisible.into());
                }
                Ok(Plan::CityStrike {
                    city: *city,
                    target: *target,
                })
            }
            Command::FoundCity { settler, name } => {
                let plot = lifecycle::can_found_city(&self.rules, &self.state, actor, *settler)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::FoundCity {
                    settler: *settler,
                    plot,
                    name: name.clone(),
                })
            }
            Command::ImproveTile {
                builder,
                improvement,
            } => {
                let plot = economy::can_build_improvement(
                    &self.rules,
                    &self.state,
                    actor,
                    *builder,
                    *improvement,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::ImproveTile {
                    builder: *builder,
                    plot,
                    improvement: *improvement,
                })
            }
            Command::FortifyUnit { unit } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor || u.movement.is_zero() || !self.rules.unit(u.kind).is_combat()
                {
                    return Err(CommandError::Rule("unit cannot fortify".into()));
                }
                Ok(Plan::Fortify(*unit))
            }
            Command::SkipUnit { unit } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor {
                    return Err(CommandError::Rule("unit not owned".into()));
                }
                Ok(Plan::Skip(*unit))
            }
            Command::PromoteUnit { unit, promotion } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor || u.movement.is_zero() || !u.can_promote() {
                    return Err(CommandError::Rule("unit cannot promote".into()));
                }
                if u.has_promotion(*promotion) {
                    return Err(CommandError::Rule("promotion already learned".into()));
                }
                let pdef = self.rules.promotion(*promotion);
                if pdef.unit_class != self.rules.unit(u.kind).class {
                    return Err(CommandError::Rule("promotion class mismatch".into()));
                }
                Ok(Plan::Promote {
                    unit: *unit,
                    promotion: *promotion,
                })
            }
            Command::UpgradeUnit { unit } => {
                let up = economy::actions::prepare_upgrade(&self.rules, &self.state, actor, *unit)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Upgrade(up))
            }
            Command::Pillage { unit } => {
                let pp = economy::actions::prepare_pillage(&self.rules, &self.state, actor, *unit)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Pillage(pp))
            }
            Command::EstablishTradeRoute {
                trader,
                destination,
            } => {
                let origin = economy::trade::can_establish_route(
                    &self.rules,
                    &self.state,
                    actor,
                    *trader,
                    *destination,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::EstablishTradeRoute {
                    trader: *trader,
                    origin,
                    destination: *destination,
                })
            }
            Command::FoundPantheon { belief } => {
                progression::religion::can_found_pantheon(&self.rules, &self.state, actor, *belief)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::FoundPantheon(*belief))
            }
            Command::FoundReligion {
                prophet,
                founder_belief,
                follower_belief,
            } => {
                let holy_city = progression::religion::can_found_religion(
                    &self.rules,
                    &self.state,
                    actor,
                    *prophet,
                    *founder_belief,
                    *follower_belief,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::FoundReligion {
                    prophet: *prophet,
                    holy_city,
                    founder_belief: *founder_belief,
                    follower_belief: *follower_belief,
                })
            }
            Command::PurchaseFaith { city, unit } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                let cost = economy::faith_purchase_cost_hundredths(
                    &self.rules,
                    &self.state,
                    *city,
                    *unit,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                if player.faith < cost {
                    return Err(CommandError::Rule("insufficient faith".into()));
                }
                Ok(Plan::PurchaseFaith {
                    city: *city,
                    unit: *unit,
                    cost,
                })
            }
            Command::SpreadReligion { unit } => {
                let (city, religion) =
                    progression::religion::can_spread_religion(&self.rules, &self.state, actor, *unit)
                        .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SpreadReligion {
                    unit: *unit,
                    city,
                    religion,
                })
            }
            Command::AssignGovernor { governor, city } => {
                diplomacy::loyalty::can_assign_governor(&self.state, actor, *governor, *city)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::AssignGovernor {
                    governor: *governor,
                    city: *city,
                })
            }
            Command::MoveProduction { city, from, .. } | Command::CancelProduction { city, index: from } => {
                let to = if let Command::MoveProduction {to, ..} = command {Some(*to)} else {None};
                let c = self.state.cities().get(*city).ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor || *from >= c.queue.len() || to.is_some_and(|i| i >= c.queue.len()) {
                    return Err(CommandError::Rule("invalid production queue edit".into()));
                }
                if let Some(0) = to {
                    economy::can_produce(&self.rules, &self.state, *city, c.queue[*from].item)
                        .map_err(|m| CommandError::Rule(m.into()))?;
                }
                Ok(Plan::EditQueue {city:*city, from:*from, to})
            }
            Command::QueueProduction { city, item } | Command::SetProduction { city, item } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                economy::can_produce(&self.rules, &self.state, *city, *item)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                let cost = economy::production_cost_hundredths(&self.rules, &self.state, actor, *item);
                let append = matches!(command, Command::QueueProduction { .. });
                if !matches!(item, ProductionItem::Unit(_) | ProductionItem::Project(_))
                    && c.queue.iter().skip(usize::from(!append)).any(|o| o.item == *item) {
                    return Err(CommandError::Rule("already queued".into()));
                }
                Ok(Plan::SetProduction {
                    city: *city, append,
                    order: ProductionOrder {
                        item: *item,
                        progress: 0,
                        cost,
                    },
                })
            }
            Command::PurchaseGold { city, item } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                economy::can_produce(&self.rules, &self.state, *city, *item)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                let cost = economy::gold_purchase_cost_hundredths(&self.rules, &self.state, *city, *item)
                    .ok_or_else(|| CommandError::Rule("item cannot be purchased with gold".into()))?;
                if player.gold < cost {
                    return Err(CommandError::Rule("insufficient gold".into()));
                }
                Ok(Plan::PurchaseGold {
                    city: *city,
                    item: *item,
                    cost,
                })
            }
            Command::SetCitizenFocus { city, focus } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                Ok(Plan::SetCitizenFocus {
                    city: *city,
                    focus: *focus,
                })
            }
            Command::ChooseTech { tech } => {
                if !progression::can_research_tech(&self.rules, &self.state, actor, *tech) {
                    return Err(CommandError::Rule("tech unavailable".into()));
                }
                Ok(Plan::ChooseTech(*tech))
            }
            Command::ChooseCivic { civic } => {
                if !progression::can_research_civic(&self.rules, &self.state, actor, *civic) {
                    return Err(CommandError::Rule("civic unavailable".into()));
                }
                Ok(Plan::ChooseCivic(*civic))
            }
            Command::SetGovernment { government } => {
                progression::can_adopt_government(&self.rules, &self.state, actor, *government)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SetGovernment(*government))
            }
            Command::SetPolicies { policies } => {
                progression::validate_policies(&self.rules, &self.state, actor, policies)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SetPolicies(policies.clone()))
            }
            Command::DeclareWar { target } => {
                diplomacy::can_declare_war(&self.state, actor, *target)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::DeclareWar(*target))
            }
            Command::MakePeace { target } => {
                diplomacy::can_make_peace(&self.state, actor, *target)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::MakePeace(*target))
            }
            Command::SendEnvoy { city_state } => {
                diplomacy::can_send_envoy(&self.state, actor, *city_state)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SendEnvoy(*city_state))
            }
            Command::EndTurn => {
                if let Some(ob) = self.obligations(actor).into_iter().next() {
                    return Err(CommandError::PendingObligation(ob));
                }
                Ok(Plan::EndTurn)
            }
        }
    }

    /// Execute one unit's queued `MoveTo` along A* path for as far as its remaining MP allows.
    fn advance_unit_move_to(&mut self, actor: PlayerId, unit: UnitId, events: &mut Vec<GameEvent>) {
        for _ in 0..16 {
            let Some(u) = self.state.units().get(unit) else {
                break;
            };
            let StandingOrder::MoveTo { destination, .. } = u.standing_order else {
                break;
            };
            if u.plot == destination {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| u.standing_order = StandingOrder::None);
                break;
            }
            if u.movement.is_zero() {
                break;
            }
            let path = movement::find_path(
                &self.rules,
                &self.state,
                &mut self.runtime,
                unit,
                destination,
                false,
                512,
            );
            let Some(next) = path.and_then(|p| p.first().copied()) else {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| u.standing_order = StandingOrder::None);
                break;
            };
            let Ok(step) = movement::prepare_step(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                unit,
                next,
            ) else {
                break;
            };
            let outcome = {
                let mut world = self.state.world_mut(&mut self.deltas);
                movement::apply_step(&self.rules, &mut world, &self.runtime, step)
            };
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
            events.push(GameEvent::UnitMoved {
                unit,
                from: step.from,
                to: step.to,
            });
            if outcome.cleared_camp {
                events.push(GameEvent::CampCleared {
                    player: actor,
                    plot: step.to,
                });
            }
            if outcome.claimed_village {
                events.push(GameEvent::VillageClaimed {
                    player: actor,
                    plot: step.to,
                });
            }
            if step.to == destination {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| u.standing_order = StandingOrder::None);
                break;
            }
        }
    }

    /// Delta-driven post-action settlement: sync spatial index, reconcile defeats & luxury
    /// amenities only when dirtied, refresh visibility for affected players, check victory.
    fn settle_after_action(&mut self, events: &mut Vec<GameEvent>) {
        // 1. Sync spatial index from command deltas.
        self.runtime.sync_spatial(&self.state, &mut self.deltas);

        // 2. Defeat check (e.g. last city captured or last settler taken).
        let defeated = if self.state.pending_capture().is_some() {
            Vec::new()
        } else {
            let mut world = self.state.world_mut(&mut self.deltas);
            lifecycle::reconcile_defeats(&self.rules, &mut world)
        };
        for pid in defeated {
            events.push(GameEvent::PlayerEliminated { player: pid });
        }

        // 3. Reconcile luxury amenities ONLY if amenities dirty bit fired.
        if self.deltas.dirty().has(DirtyMask::AMENITIES) {
            let mut world = self.state.world_mut(&mut self.deltas);
            economy::reconcile_luxury_amenities(&self.rules, &mut world);
        }

        // 4. Sync spatial index again if defeats removed units.
        self.runtime.sync_spatial(&self.state, &mut self.deltas);

        // 5. Refresh visibility only for players touched by deltas.
        let dirty_vis = self
            .runtime
            .dirty_visibility_mask(&self.state, &self.deltas);
        if !dirty_vis.is_empty() {
            let mut world = self.state.world_mut(&mut self.deltas);
            visibility::refresh_player_mask(&self.rules, &mut world, &mut self.runtime, dirty_vis);
        }

        // 6. Victory check.
        if let Some(v) = lifecycle::evaluate_victory(&self.state) {
            let mut world = self.state.world_mut(&mut self.deltas);
            world.set_victory(v);
            events.push(GameEvent::VictoryAchieved {
                winner: v.winner,
                kind: v.kind,
                turn: v.turn,
            });
        }

        if self.verify_runtime {
            self.runtime
                .verify_matches_rebuild(&self.state)
                .expect("SimRuntime spatial index drifted from authoritative GameState");
        }
        self.deltas.clear();
    }

    /// End current player's activation (healing, round wrap, advance to next living player).
    fn finish_activation(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        // End-of-turn Tourism + unit & city healing (verified Civ VI order: runs at deactivation).
        {
            let mut world = self.state.world_mut(&mut self.deltas);
            progression::culture::settle_tourism(&self.rules, &mut world, actor);
        }
        self.settle_deactivation_healing(actor);
        self.settle_after_action(events);
        if self.state.phase() == Phase::Finished {
            return;
        }

        self.advance_roster(actor, events);
    }

    fn advance_roster(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        // Advance roster to next living player; wrap turn counter when looping back.
        let total = self.state.players().slot_count();
        let mut next = None;
        let mut wrapped = false;
        for step in 1..=total {
            let raw = (actor.index() + step) % total;
            if actor.index() + step >= total {
                wrapped = true;
            }
            let pid = PlayerId::from_index(raw);
            if self.state.players().get(pid).is_some_and(|p| p.alive) {
                next = Some(pid);
                break;
            }
        }

        let Some(next_player) = next else {
            let mut world = self.state.world_mut(&mut self.deltas);
            world.set_phase(Phase::Finished);
            return;
        };

        if wrapped {
            let new_turn = self.state.turn() + 1;
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.set_turn(new_turn);
            }
            self.settle_round_boundary(events);
            if self.state.phase() == Phase::Finished {
                return;
            }
        }

        {
            let mut world = self.state.world_mut(&mut self.deltas);
            world.set_active_player(next_player);
        }
        self.begin_activation(next_player, events);
        // A rebellion may have eliminated the newly activated player.
        if self.state.phase() != Phase::Finished
            && self.state.players().get(next_player).is_some_and(|p| !p.alive) {
            self.advance_roster(next_player, events);
        }
    }

    fn settle_deactivation_healing(&mut self, actor: PlayerId) {
        let units: Vec<UnitId> = self
            .state
            .players()
            .get(actor)
            .map(|p| p.units.clone())
            .unwrap_or_default();

        for uid in units {
            let Some(u) = self.state.units().get(uid) else {
                continue;
            };
            if u.acted_this_turn || u.hp >= Unit::MAX_HP {
                continue;
            }
            let def = self.rules.unit(u.kind);
            let owner_of_plot = self.state.board().owner(u.plot);
            let in_own_city = self
                .state
                .city_at_plot(u.plot)
                .is_some_and(|(_, c)| c.owner == actor);
            let heal: i16 = match def.domain {
                Domain::Sea => {
                    if owner_of_plot == Some(actor) {
                        20
                    } else {
                        0
                    }
                }
                _ => {
                    if in_own_city {
                        20
                    } else if owner_of_plot == Some(actor) {
                        15
                    } else if owner_of_plot.is_none() {
                        10
                    } else {
                        5
                    }
                }
            };
            if heal > 0 {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(uid, |u| {
                    u.hp = (u.hp + heal).min(Unit::MAX_HP);
                });
            }
        }

        // Heal cities (+20 HP if below max_hp).
        let cities: Vec<CityId> = self
            .state
            .players()
            .get(actor)
            .map(|p| p.cities.clone())
            .unwrap_or_default();
        for cid in cities {
            if self
                .state
                .cities()
                .get(cid)
                .is_some_and(|c| c.hp < c.max_hp)
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_city(cid, |c| {
                    c.hp = (c.hp + 20).min(c.max_hp);
                });
            }
        }
    }

    /// Round boundary: update world era, periodic barbarian camp spawns (world object only).
    fn settle_round_boundary(&mut self, events: &mut Vec<GameEvent>) {
        // Update world era to max major player era.
        let max_era = self
            .state
            .players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
            .map(|(_, p)| p.era)
            .max()
            .unwrap_or(self.state.world_era());
        if max_era > self.state.world_era() {
            let mut world = self.state.world_mut(&mut self.deltas);
            for (player, age) in progression::ages::advance(&mut world, max_era) {
                events.push(GameEvent::AgeStarted { player, age, era: max_era });
            }
        }

        // Barbarian camps spawn a unit every 12 turns if camp plot is unoccupied (cap total barb units).
        let barb_id = self
            .state
            .players()
            .iter()
            .find(|(_, p)| p.alive && p.kind == PlayerKind::Barbarian)
            .map(|(id, _)| id);
        if let Some(barb_id) = barb_id {
            let barb_units = self
                .state
                .players()
                .get(barb_id)
                .map_or(0, |p| p.units.len());
            if barb_units < 12 {
                let mut spawns = Vec::new();
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    for camp in world.camps_mut() {
                        camp.turns_since_spawn += 1;
                        if camp.turns_since_spawn >= 12 {
                            camp.turns_since_spawn = 0;
                            spawns.push(camp.plot);
                        }
                    }
                }
                for plot in spawns {
                    if !self.runtime.has_any_unit(plot) {
                        let def = self.rules.unit(self.stock_ids.warrior);
                        let mp = MovementPoints::from_whole(def.base_movement as u32);
                        let mut world = self.state.world_mut(&mut self.deltas);
                        world.spawn_unit(Unit {
                            id: UnitId::NONE,
                            owner: barb_id,
                            kind: self.stock_ids.warrior,
                            plot,
                            hp: Unit::MAX_HP,
                            movement: mp,
                            movement_start: mp,
                            has_moved: false,
                            attacks_remaining: 1,
                            charges: 0,
                            xp: 0,
                            level: 0,
                            promotions: c6_core::BitMask64::EMPTY,
                            fortified_turns: 0,
                            embarked: false,
                            standing_order: StandingOrder::None,
                            acted_this_turn: false,
                            religion: None,
                        });
                    }
                }
            }
        }

        self.settle_after_action(events);
    }

    /// Start-of-turn settlement in exact verified Civ VI order:
    /// Science -> Gold -> Culture -> Faith -> Influence -> Resources -> Per-City (Prod/Growth/Borders/Citizens) -> Units readiness.
    fn begin_activation(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        events.push(GameEvent::TurnStarted {
            turn: self.state.turn(),
            player: actor,
        });
        let Some(player_kind) = self.state.players().get(actor).map(|p| p.kind) else {
            return;
        };

        if player_kind != PlayerKind::Barbarian {
            // Aggregate empire opening yields across all owned cities.
            let cities: Vec<CityId> = self
                .state
                .players()
                .get(actor)
                .map(|p| p.cities.clone())
                .unwrap_or_default();
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::collect_strategic_resources(&self.rules, &mut world, actor);
                economy::power::settle(&self.rules, &mut world, actor);
            }
            let mut total = Yields::ZERO;
            let mut bldg_maint = 0i32;
            for &cid in &cities {
                total += economy::city_yields(&self.rules, &self.state, cid);
                if let Some(c) = self.state.cities().get(cid) {
                    for bi in c.buildings.iter_ones() {
                        if !c.pillaged_buildings.contains(bi) {
                            bldg_maint += self.rules.buildings[bi].maintenance;
                        }
                    }
                    for &did in &c.districts {
                        if let Some(d) = self.state.districts().get(did)
                            && d.completed
                            && !d.pillaged
                        {
                            bldg_maint += self.rules.district(d.kind).maintenance;
                        }
                    }
                }
            }
            let unit_disc = modifiers::sum_i32(
                &self.rules,
                &self.state,
                TargetKind::Player,
                Channel::MaintenanceDiscount,
                &EvalContext::for_player(actor),
            );
            let unit_maint: i32 = self
                .state
                .players()
                .get(actor)
                .into_iter()
                .flat_map(|p| p.units.iter())
                .filter_map(|&uid| self.state.units().get(uid))
                .map(|u| (self.rules.unit(u.kind).maintenance - unit_disc).max(0))
                .sum();

            // 1. Science.
            let completed_tech = {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::credit_science(&self.rules, &mut world, actor, total.science)
            };
            if let Some(tech) = completed_tech {
                events.push(GameEvent::TechCompleted {
                    player: actor,
                    tech,
                });
            }

            // 2. Gold treasury & maintenance.
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                let net_gold = (total.gold as i64) - ((bldg_maint + unit_maint) as i64) * 100;
                if let Some(p) = world.player_mut(actor) {
                    p.gold = (p.gold + net_gold).max(0);
                    p.faith = p.faith.saturating_add(total.faith.max(0) as i64);
                }
            }

            // 3. Culture (Civics).
            let completed_civic = {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::credit_culture(&self.rules, &mut world, actor, total.culture)
            };
            if let Some(civic) = completed_civic {
                events.push(GameEvent::CivicCompleted {
                    player: actor,
                    civic,
                });
            }

            // 4. Influence, Strategic Resources, Passive Religion, Great People, and Trade Routes.
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::settle_influence(&mut world, actor);
                progression::religion::settle_passive_pressure(&mut world, actor);
                progression::great_people::settle_great_people(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    actor,
                );
                economy::trade::settle_routes(&mut world, actor);
            }
            self.runtime.sync_spatial(&self.state, &mut self.deltas);

            // 5. Per-city settlement (Production -> Growth -> Borders -> Loyalty -> Citizens -> Combat Restore).
            for cid in cities {
                let completed = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    let item = economy::settle_city_activation(
                        &self.rules,
                        &mut world,
                        &self.runtime,
                        cid,
                    );
                    if let Some(it) = item {
                        progression::boosts::on_production_completed(
                            &self.rules,
                            self.stock_ids,
                            &mut world,
                            actor,
                            it,
                        );
                    }
                    if let Some(pop) = world.state().cities().get(cid).map(|c| c.population) {
                        progression::boosts::on_city_grew(
                            &self.rules,
                            self.stock_ids,
                            &mut world,
                            actor,
                            pop,
                        );
                    }
                    item
                };
                self.runtime.sync_spatial(&self.state, &mut self.deltas);
                if let Some(item) = completed {
                    events.push(GameEvent::ProductionCompleted { city: cid, item });
                }
                let mut world = self.state.world_mut(&mut self.deltas);
                if player_kind != PlayerKind::FreeCities
                    && diplomacy::loyalty::settle_city_loyalty(&self.rules, &mut world, &self.runtime, cid)
                    && let Some(new_owner) = lifecycle::ownership::rebel(
                        &self.rules, self.stock_ids, &mut world, cid,
                    )
                {
                    events.push(GameEvent::CityRebelled { city: cid, previous_owner: actor, new_owner });
                    self.runtime.sync_spatial(&self.state, &mut self.deltas);
                }
            }
        }

        // 6. Units readiness restore.
        let units: Vec<UnitId> = self
            .state
            .players()
            .get(actor)
            .map(|p| p.units.clone())
            .unwrap_or_default();
        for uid in &units {
            let max_mp = movement::max_movement(&self.rules, &self.state, *uid);
            let is_combat = self
                .state
                .units()
                .get(*uid)
                .is_some_and(|u| self.rules.unit(u.kind).is_combat());
            let mut world = self.state.world_mut(&mut self.deltas);
            world.edit_unit(*uid, |u| {
                if u.standing_order == StandingOrder::Fortify && !u.acted_this_turn {
                    u.fortified_turns = (u.fortified_turns + 1).min(2);
                }
                if u.standing_order == StandingOrder::Skip {
                    u.standing_order = StandingOrder::None;
                }
                u.movement = max_mp;
                u.movement_start = max_mp;
                u.has_moved = false;
                u.attacks_remaining = if is_combat { 1 } else { 0 };
                u.acted_this_turn = false;
            });
        }

        // Continue any queued MoveTo standing orders.
        for uid in units {
            if self
                .state
                .units()
                .get(uid)
                .is_some_and(|u| matches!(u.standing_order, StandingOrder::MoveTo { .. }))
            {
                self.advance_unit_move_to(actor, uid, events);
            }
        }

        self.settle_after_action(events);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::MapProfile;

    #[test]
    fn vertical_slice_found_move_research_produce_combat_and_snapshot() {
        let mut sim = Simulator::new_stock(MatchConfig {
            seed: 42,
            map_seed: 42,
            profile: MapProfile::Custom {
                width: 24,
                height: 16,
                wrap_x: true,
            },
            major_players: 2,
            city_states: 1,
            barbarians: true,
            tribal_villages: true,
            turn_limit: 50,
        })
        .with_runtime_verification(true);

        let ids = sim.stock_ids();
        let p0 = PlayerId::new(0);
        assert_eq!(sim.state().active_player(), p0);

        // Find player 0's settler and found a capital.
        let settler = sim
            .state()
            .players()
            .get(p0)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|&uid| sim.state().units().get(uid).unwrap().kind == ids.settler)
            .unwrap();

        let report = sim
            .execute(
                p0,
                Command::FoundCity {
                    settler,
                    name: "Rome".into(),
                },
            )
            .unwrap();
        assert!(report
            .events
            .iter()
            .any(|e| matches!(e, GameEvent::CityFounded { .. })));

        // EndTurn must reject until obligations (tech, civic, production) are resolved!
        assert!(matches!(
            sim.execute(p0, Command::EndTurn),
            Err(CommandError::PendingObligation(_))
        ));

        let city = sim.state().players().get(p0).unwrap().cities[0];
        sim.execute(p0, Command::ChooseTech { tech: ids.mining })
            .unwrap();
        sim.execute(
            p0,
            Command::ChooseCivic {
                civic: ids.c_code_of_laws,
            },
        )
        .unwrap();
        sim.execute(
            p0,
            Command::SetProduction {
                city,
                item: ProductionItem::Unit(ids.warrior),
            },
        )
        .unwrap();

        // Snapshot round-trip through JSON must produce identical GameState!
        let snap = sim.snapshot();
        let json = serde_json::to_string(&snap).unwrap();
        let restored: GameState = serde_json::from_str(&json).unwrap();
        assert_eq!(snap, restored);

        // Now EndTurn succeeds and advances to Player 1.
        sim.execute(p0, Command::EndTurn).unwrap();
        assert_eq!(sim.state().active_player(), PlayerId::new(1));
    }

    #[test]
    fn combat_forecast_matches_execution_strengths_and_river_penalty() {
        let (rules, ids) = stock_rules();
        let mut state = GameState::new(
            7,
            7,
            100,
            c6_state::Board::new(10, 8, false, c6_rules::Terrain::Grassland),
            rules.wonders.len(),
        );
        let mut deltas = DeltaLog::new();
        let (p0, p1, u0, u1, p_atk, p_def) = {
            let mut w = state.world_mut(&mut deltas);
            let p0 = w.add_player(c6_state::Player::new(
                PlayerId::NONE,
                "A".into(),
                PlayerKind::Major,
                80,
                rules.techs.len(),
                rules.civics.len(),
                rules.units.len(),
                rules.resources.len(),
                ids.chiefdom,
            ));
            let p1 = w.add_player(c6_state::Player::new(
                PlayerId::NONE,
                "B".into(),
                PlayerKind::Major,
                80,
                rules.techs.len(),
                rules.civics.len(),
                rules.units.len(),
                rules.resources.len(),
                ids.chiefdom,
            ));
            w.set_war(p0, p1, true);
            let p_atk = w.state().board().geometry().plot_at(4, 4).unwrap();
            let p_def = w
                .state()
                .board()
                .geometry()
                .neighbor(p_atk, c6_core::Direction::East)
                .unwrap();
            w.set_river(p_atk, c6_core::Direction::East);
            let mp = MovementPoints::from_whole(2);
            let mk = |owner, plot| Unit {
                id: UnitId::NONE,
                owner,
                kind: ids.warrior,
                plot,
                hp: 100,
                movement: mp,
                movement_start: mp,
                has_moved: false,
                attacks_remaining: 1,
                charges: 0,
                xp: 0,
                level: 0,
                promotions: c6_core::BitMask64::EMPTY,
                fortified_turns: 0,
                embarked: false,
                standing_order: StandingOrder::None,
                acted_this_turn: false,
                religion: None,
            };
            let u0 = w.spawn_unit(mk(p0, p_atk));
            let u1 = w.spawn_unit(mk(p1, p_def));
            (p0, p1, u0, u1, p_atk, p_def)
        };
        let mut sim = Simulator::from_parts(Arc::clone(rules), ids, state).with_runtime_verification(true);
        {
            let mut d = DeltaLog::new();
            let mut w = sim.state.world_mut(&mut d);
            visibility::refresh_all(&sim.rules, &mut w, &mut sim.runtime);
        }
        let plan = combat::prepare_unit_attack(
            sim.rules(),
            sim.state(),
            sim.runtime(),
            p0,
            u0,
            AttackMode::Melee,
            p_def,
        )
        .unwrap();
        let fc = combat::forecast_attack(sim.rules(), sim.state(), sim.runtime(), plan);
        // Defender gets +5 river crossing bonus -> 25 vs 20!
        assert_eq!(fc.attacker_strength, 20);
        assert_eq!(fc.defender_strength, 25);
        assert!(fc.attacker_damage > fc.defender_damage);
        let _ = (p1, u1, p_atk);

        let report = sim
            .execute(
                p0,
                Command::Attack {
                    attacker: u0,
                    mode: AttackMode::Melee,
                    plot: p_def,
                },
            )
            .unwrap();
        assert!(report
            .events
            .iter()
            .any(|e| matches!(e, GameEvent::CombatResolved { .. })));
    }
}
