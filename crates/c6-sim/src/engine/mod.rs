//! Simulation host and public engine interface.

pub(crate) mod arrivals;
mod commands;
mod decision;
pub use decision::{Decision, DecisionDraws};
mod dispatch;
mod domains;
pub use domains::*;
pub(crate) mod healing;
mod orders;
#[cfg(test)]
mod tests;
mod turn;
pub(crate) use turn::income::{Scope as IncomeScope, opening_income, report_progress};
mod validation;

pub use commands::{Command, CommandError, CommandReport, GameEvent, Obligation};

use crate::progression;
use crate::runtime::SimRuntime;
use crate::state::{GameState, PlayerKind};
use crate::world::MatchConfig;
use c6_core::PlayerId;
use c6_rules::GameSpeed;
use c6_rules::{CompiledRules, StockIds, stock_rules};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamMatchError {
    CityStates(crate::CityStateSelectionError),
    Teams(crate::state::TeamSetupError),
}

#[cfg(feature = "native-replay")]
#[derive(Clone)]
enum OpeningPolicy {
    Government(c6_core::GovernmentKind),
    Cards(Vec<c6_core::PolicyKind>),
    Placements(Vec<crate::state::PolicyPlacement>),
    // A new government changes the interpretation of physical slot indices.
    Slots(Vec<(usize, c6_core::PolicyKind)>),
}

#[cfg(feature = "native-replay")]
impl OpeningPolicy {
    fn prepare(
        &self,
        sim: &Simulator,
        actor: PlayerId,
    ) -> Result<Option<progression::government::PolicyChange>, CommandError> {
        use progression::government::{self, Loadout};
        let (r, s) = (sim.rules(), &sim.state);
        let player = s
            .players()
            .get(actor)
            .ok_or(CommandError::PlayerEliminated)?;
        let resolved;
        let loadout = match self {
            Self::Government(gov) => {
                progression::can_adopt_government(r, s, actor, *gov)?;
                return Ok(None);
            }
            Self::Cards(cards) => Loadout::Auto(cards),
            Self::Placements(add) => Loadout::Edit(&[], add),
            Self::Slots(slots) => {
                resolved = government::policy_placements(r, s, player, slots)
                    .map_err(|_| CommandError::Rule("invalid policy slot".into()))?;
                Loadout::Edit(&[], &resolved)
            }
        };
        Ok(government::prepare(r, s, player, loadout)?)
    }
}

/// High-throughput simulation host owning immutable `CompiledRules`, pure serializable
/// `GameState`, and non-serializable derived `SimRuntime`.
pub struct Simulator {
    rules: Arc<CompiledRules>,
    stock_ids: StockIds,
    state: GameState,
    runtime: SimRuntime,
    pub(crate) verify_runtime: bool,
    reconciled: bool,
    #[cfg(feature = "native-replay")]
    opening_policies: std::collections::VecDeque<(PlayerId, OpeningPolicy)>,
    #[cfg(feature = "native-replay")]
    external_ai: bool,
    #[cfg(feature = "native-replay")]
    progression_responses: Vec<validation::ProgressionResponse>,
    #[cfg(feature = "native-replay")]
    finished_orders: Option<PlayerId>,
    #[cfg(feature = "native-replay")]
    automation_cursor: (usize, Option<c6_core::TradeRouteId>),
    #[cfg(feature = "native-replay")]
    initial_danger: Option<(PlayerId, crate::movement::CivilianDanger)>,
}

impl Simulator {
    // A route can trigger new searches and visibility changes as it advances.
    fn with_route_buffers<T>(
        &mut self,
        run: impl FnOnce(&mut Self, &mut crate::runtime::RouteBuffers) -> T,
    ) -> T {
        let mut buffers = std::mem::take(&mut self.runtime.scratch.route);
        let result = run(self, &mut buffers);
        self.runtime.scratch.route = buffers;
        result
    }

    pub fn new_stock(cfg: MatchConfig) -> Self {
        Self::new_stock_at_speed(cfg, GameSpeed::Standard)
    }

    /// Use the standard roster and speed with an explicit set of win conditions.
    pub fn new_stock_with_victories(
        cfg: MatchConfig,
        victories: crate::state::VictoryOptions,
    ) -> Self {
        Self::new_stock_with_setup(
            cfg,
            crate::StockSetup {
                victories,
                ..Default::default()
            },
        )
        .expect("default roster and city-state selection")
    }

    /// Game speed never overwrites cfg.turn_limit. Use MatchConfig::with_stock_turn_limit
    /// to select the normal duration for the selected speed.
    pub fn new_stock_at_speed(cfg: MatchConfig, speed: GameSpeed) -> Self {
        Self::new_stock_with_options_at_speed(
            cfg,
            &[],
            Default::default(),
            Default::default(),
            speed,
        )
        .expect("default city-state selection")
    }

    /// Assign leaders in major-player order. Unspecified slots use neutral rules.
    pub fn new_stock_with_leaders(cfg: MatchConfig, leaders: &[c6_rules::Leader]) -> Self {
        Self::new_stock_with_roster(cfg, leaders, Default::default())
            .expect("default city-state selection")
    }

    /// Set major leaders and fixed or excluded city-states in player order.
    pub fn new_stock_with_roster(
        cfg: MatchConfig,
        leaders: &[c6_rules::Leader],
        minors: crate::CityStateSelection<'_>,
    ) -> Result<Self, crate::CityStateSelectionError> {
        Self::new_stock_with_options(cfg, leaders, minors, Default::default())
    }

    /// Choose map-generation options without overriding the caller's roster.
    pub fn new_stock_with_options(
        cfg: MatchConfig,
        leaders: &[c6_rules::Leader],
        minors: crate::CityStateSelection<'_>,
        options: crate::MapOptions,
    ) -> Result<Self, crate::CityStateSelectionError> {
        Self::new_stock_with_options_at_speed(cfg, leaders, minors, options, GameSpeed::Standard)
    }
    pub fn new_stock_with_options_at_speed(
        cfg: MatchConfig,
        leaders: &[c6_rules::Leader],
        minors: crate::CityStateSelection<'_>,
        options: crate::MapOptions,
        speed: GameSpeed,
    ) -> Result<Self, crate::CityStateSelectionError> {
        let (rules, stock_ids) = stock_rules();
        let state = crate::world::generate_at_speed(
            rules, stock_ids, cfg, leaders, minors, options, speed,
        )?;
        let mut sim = Self::from_parts(Arc::clone(rules), stock_ids, state);
        sim.initialize_match();
        Ok(sim)
    }

    /// Assign one explicit team ID per major, in seat order. The stock
    /// setup phase pairs teammates after placing all starting positions.
    pub fn new_stock_with_teams(
        cfg: MatchConfig,
        leaders: &[c6_rules::Leader],
        minors: crate::CityStateSelection<'_>,
        options: crate::MapOptions,
        teams: &[c6_core::TeamId],
    ) -> Result<Self, TeamMatchError> {
        Self::new_stock_with_teams_at_speed(
            cfg,
            leaders,
            minors,
            options,
            teams,
            GameSpeed::Standard,
        )
    }
    pub fn new_stock_with_teams_at_speed(
        cfg: MatchConfig,
        leaders: &[c6_rules::Leader],
        minors: crate::CityStateSelection<'_>,
        options: crate::MapOptions,
        teams: &[c6_core::TeamId],
        speed: GameSpeed,
    ) -> Result<Self, TeamMatchError> {
        Self::new_stock_with_setup(
            cfg,
            crate::StockSetup {
                leaders,
                minors,
                options,
                teams: Some(teams),
                speed,
                ..Default::default()
            },
        )
    }

    /// Configure speed, team membership and each participant's handicap
    /// before placing starting units and initializing their sight.
    pub fn new_stock_with_setup(
        cfg: MatchConfig,
        setup: crate::StockSetup<'_>,
    ) -> Result<Self, TeamMatchError> {
        let (rules, stock_ids) = stock_rules();
        let mut state = crate::world::generate_seats(rules, stock_ids, cfg, setup)
            .map_err(TeamMatchError::CityStates)?;
        if let Some(teams) = setup.teams {
            state
                .world_mut(&mut crate::SimRuntime::setup())
                .initialize_teams(teams)
                .map_err(TeamMatchError::Teams)?;
        }
        state
            .world_mut(&mut crate::SimRuntime::setup())
            .set_victory_options(setup.victories);
        let mut sim = Self::from_parts(Arc::clone(rules), stock_ids, state);
        sim.initialize_match();
        Ok(sim)
    }

    /// Initialize the stock seats on a recorded turn-one map. Only the
    /// pre-activation opening can set the synchronized random stream.
    #[cfg(feature = "native-replay")]
    pub fn from_recorded_map(
        catalog: (Arc<CompiledRules>, StockIds),
        mut state: GameState,
        cfg: MatchConfig,
        setup: crate::StockSetup<'_>,
        starts: &[c6_core::PlotId],
        opening_rng: c6_core::StockRng,
    ) -> Result<Self, TeamMatchError> {
        let (rules, ids) = catalog;
        crate::world::populate_recording(&rules, ids, &mut state, cfg, setup, starts)
            .map_err(TeamMatchError::CityStates)?;
        let mut context = crate::SimRuntime::setup();
        let mut world = state.world_with_rules(&rules, &mut context);
        if let Some(teams) = setup.teams {
            world
                .initialize_teams(teams)
                .map_err(TeamMatchError::Teams)?;
        }
        world.set_victory_options(setup.victories);
        if world.state().pantheon_founder().is_none() {
            progression::religion::select_pantheon_founder(&mut world);
        }
        *world.gameplay_rng() = opening_rng;
        let mut sim = Self::from_parts(rules, ids, state);
        sim.external_ai = true;
        sim.initialize_match();
        Ok(sim)
    }

    /// Windows can save after DoAutomation and before the next seat
    /// activates (Online 57798). Expose that point without re-running
    /// the orders when EndTurn advances to the next player.
    #[cfg(feature = "native-replay")]
    pub fn finish_recorded_orders(&mut self) {
        let actor = self.state.active_player();
        assert!(self.external_ai && self.finished_orders.is_none());
        self.finish_orders_and_contacts(actor, &mut Vec::new());

        self.finished_orders = Some(actor);
    }

    /// Replay the native AI’s random choices.
    /// Advance normally, with no way to load a later seed or skip to a count.
    #[cfg(feature = "native-replay")]
    pub fn replay_choice(&mut self, bound: u16) -> u32 {
        self.world_mut().gameplay_rng().below(u32::from(bound))
    }

    /// XP2 can choose policies during civic completion, before faith and production.
    /// Keep the request until the matching seat can legally make the change.
    #[cfg(feature = "native-replay")]
    pub fn request_opening_policies(
        &mut self,
        actor: PlayerId,
        policies: Vec<c6_core::PolicyKind>,
    ) {
        assert!(self.opening_policies.is_empty());
        self.opening_policies
            .push_back((actor, OpeningPolicy::Cards(policies)));
    }

    #[cfg(feature = "native-replay")]
    pub fn request_opening_policy_slots(
        &mut self,
        actor: PlayerId,
        add: Vec<crate::state::PolicyPlacement>,
    ) {
        assert!(self.opening_policies.is_empty());
        self.opening_policies
            .push_back((actor, OpeningPolicy::Placements(add)));
    }

    /// The AI can change government and then fill the newly available slots
    /// within the same civic unlock, before the first city settles.
    #[cfg(feature = "native-replay")]
    pub fn request_opening_government(
        &mut self,
        actor: PlayerId,
        government: c6_core::GovernmentKind,
        slots: Vec<(usize, c6_core::PolicyKind)>,
    ) {
        assert!(self.opening_policies.is_empty());
        self.opening_policies
            .push_back((actor, OpeningPolicy::Government(government)));
        if !slots.is_empty() {
            self.opening_policies
                .push_back((actor, OpeningPolicy::Slots(slots)));
        }
    }

    #[cfg(feature = "native-replay")]
    pub fn check_opening_policies(&self) -> Result<(), CommandError> {
        if let Some((actor, cmd)) = self.opening_policies.front() {
            cmd.prepare(self, *actor)?;
            return Err(CommandError::Rule(
                "policy request did not run during activation".into(),
            ));
        }
        Ok(())
    }

    pub fn from_parts(
        rules: Arc<CompiledRules>,
        stock_ids: StockIds,
        mut state: GameState,
    ) -> Self {
        let mut context = SimRuntime::setup();
        let mut w = state.world_with_rules(&rules, &mut context);
        if w.state().pantheon_founder().is_none() {
            progression::religion::select_pantheon_founder(&mut w);
        }
        progression::research::initialize(&mut w);
        progression::great_people::initialize(&mut w);
        let runtime = SimRuntime::live(&state, &rules);
        Self {
            rules,
            stock_ids,
            state,
            runtime,
            verify_runtime: false,
            reconciled: false,
            #[cfg(feature = "native-replay")]
            opening_policies: Default::default(),
            #[cfg(feature = "native-replay")]
            external_ai: false,
            #[cfg(feature = "native-replay")]
            progression_responses: Vec::new(),
            #[cfg(feature = "native-replay")]
            finished_orders: None,
            #[cfg(feature = "native-replay")]
            automation_cursor: (0, None),
            #[cfg(feature = "native-replay")]
            initial_danger: None,
        }
    }

    pub fn from_snapshot(mut state: GameState) -> Self {
        let (rules, stock_ids) = stock_rules();
        let mut context = SimRuntime::setup();
        let mut w = state.world_with_rules(rules, &mut context);
        w.extend_catalog();
        crate::world::barbarians::refresh_conversion(&mut w);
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
    pub fn world_mut(&mut self) -> crate::WorldMut<'_> {
        self.state.world_with_rules(&self.rules, &mut self.runtime)
    }
    pub fn world(&self) -> crate::World<'_> {
        crate::World::from_parts(&self.rules, &self.state, &self.runtime)
    }
    pub fn runtime_mut(&mut self) -> &mut SimRuntime {
        &mut self.runtime
    }

    /// Snapshot the pure authoritative `GameState` (zero runtime state leaked).
    pub fn snapshot(&self) -> GameState {
        self.state.clone()
    }

    pub fn iter_obligations(&self, actor: PlayerId) -> impl Iterator<Item = Obligation> + '_ {
        iter_obligations(&self.rules, &self.state, actor)
    }

    pub fn obligations(&self, actor: PlayerId) -> Vec<Obligation> {
        self.iter_obligations(actor).collect()
    }
}

/// Single source for end-turn validation and player-facing choices.
/// A pending capture temporarily supersedes every other decision.
pub fn iter_obligations<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    actor: PlayerId,
) -> impl Iterator<Item = Obligation> + 'a {
    let player = state
        .players()
        .get(actor)
        .filter(|_| state.phase() != crate::state::Phase::Finished);
    let capture = state
        .pending_capture()
        .filter(|_| player.is_some() && state.active_player() == actor)
        .map(|c| Obligation::ResolveCapture(c.city));
    let major = player.filter(|p| capture.is_none() && p.alive && p.kind == PlayerKind::Major);
    let voter = major;
    let major = major.filter(|_| state.congress().agenda.is_empty());
    let dedication = major
        .filter(|p| p.ages.dedication_choices > 0)
        .map(|_| Obligation::ChooseDedication);
    let claims = major.into_iter().flat_map(move |_| {
        c6_rules::GreatPersonClass::TIMELINE
            .into_iter()
            .filter_map(move |class| {
                let offer = state.great_people().offer(class)?;
                (offer.claimant == Some(actor)
                    && progression::great_people::validate(
                        rules,
                        state,
                        actor,
                        progression::great_people::Order::Recruit(offer.person),
                    )
                    .is_ok())
                .then_some(Obligation::ClaimGreatPerson(offer.person))
            })
    });
    let choices = major
        .filter(|p| !p.cities.is_empty())
        .into_iter()
        .flat_map(move |p| {
            let tech = p.current_tech.is_none()
                && rules
                    .techs
                    .iter()
                    .any(|t| progression::can_research_tech(rules, state, actor, t.kind));
            let civic = p.current_civic.is_none()
                && rules
                    .civics
                    .iter()
                    .any(|c| progression::can_research_civic(rules, state, actor, c.kind));
            let production = p
                .cities
                .iter()
                .copied()
                .filter(|&id| state.cities().get(id).is_some_and(|c| c.queue.is_empty()))
                .map(Obligation::ChooseProduction);
            tech.then_some(Obligation::ChooseTech)
                .into_iter()
                .chain(civic.then_some(Obligation::ChooseCivic))
                .chain(production)
                .chain(
                    progression::government::needs_review(state, p)
                        .then_some(Obligation::ConsiderGovernment),
                )
                .chain(
                    progression::government::needs_cards(rules, state, p)
                        .then_some(Obligation::ChoosePolicies),
                )
        });
    let escapes = major.into_iter().flat_map(|p| {
        p.spies_in_slot_order()
            .filter(|(_, agent)| agent.escape.is_some())
            .map(|(i, _)| Obligation::EscapeSpy(i))
    });
    let votes = voter
        .into_iter()
        .flat_map(move |_| state.congress().pending(actor).map(Obligation::Vote));
    let submit = voter
        .filter(|_| {
            !state.congress().agenda.is_empty()
                && state.active_player() == actor
                && !state.congress().submitted(actor)
                && state.congress().pending(actor).next().is_none()
        })
        .map(|_| Obligation::SubmitCongress);
    let session = major
        .filter(|_| state.pending_capture().is_none())
        .and_then(|_| crate::diplomacy::sessions::obligation(state, actor));
    capture
        .into_iter()
        .chain(session)
        .chain(
            major
                .and_then(|_| progression::archaeology::pending(state, actor))
                .map(|a| Obligation::ChooseArtifactPlayer(a.unit)),
        )
        .chain(escapes)
        .chain(votes)
        .chain(submit)
        .chain(dedication)
        .chain(claims)
        .chain(major.and_then(|p| progression::religion::obligation(state, p)))
        .chain(choices)
}
