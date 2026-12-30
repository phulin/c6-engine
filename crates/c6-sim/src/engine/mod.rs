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
pub(crate) mod turn;
pub(crate) use turn::income::{activate_components, opening_income};
mod validation;

pub use commands::{Command, CommandError, Notice, Obligation, Observation};

use crate::progression;
use crate::runtime::SimRuntime;
use crate::state::{GameState, PlayerKind};
use crate::world::MatchConfig;
use c6_core::PlayerId;
use c6_rules::CompiledRules;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamMatchError {
    CityStates(crate::CityStateSelectionError),
    Teams(crate::state::TeamSetupError),
}

#[cfg(feature = "native-replay")]
#[derive(Clone, Debug)]
pub(crate) enum OpeningPolicy {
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
        world: crate::World<'_>,
        actor: PlayerId,
    ) -> Result<Option<progression::government::PolicyChange>, CommandError> {
        use progression::government::{self, Loadout};
        let (r, s) = (world.rules, world.state);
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
    state: GameState,
    runtime: SimRuntime,
    pub(crate) verify_runtime: bool,
    reconciled: bool,
    #[cfg(feature = "native-replay")]
    external_ai: bool,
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
        Self::new_stock_with_setup(cfg, Default::default()).expect("default roster")
    }

    pub fn new_stock_with_setup(
        cfg: MatchConfig,
        setup: crate::StockSetup<'_>,
    ) -> Result<Self, TeamMatchError> {
        let state = crate::world::generate(cfg, setup)?;
        let mut sim = Self::from_parts(cfg.content.compiled().clone(), state);
        sim.initialize_match();
        Ok(sim)
    }

    /// Initialize the stock seats on a recorded turn-one map. Only the
    /// pre-activation opening can set the synchronized random stream.
    #[cfg(feature = "native-replay")]
    pub fn from_recorded_map(
        mut state: GameState,
        cfg: MatchConfig,
        setup: crate::StockSetup<'_>,
        starts: &[c6_core::PlotId],
        opening_rng: c6_core::StockRng,
    ) -> Result<Self, TeamMatchError> {
        let rules = cfg.content.compiled().clone();
        state.content = cfg.content;
        let mut context = SimRuntime::setup();
        let mut world = state.world_mut(&mut context);
        crate::world::populate_recording(&mut world, cfg, setup, starts)?;
        if world.state().pantheon_founder().is_none() {
            progression::religion::select_pantheon_founder(&mut world);
        }
        *world.gameplay_rng() = opening_rng;
        let mut sim = Self::from_parts(rules, state);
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
        self.finish_orders_and_contacts(actor);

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
        assert!(self.runtime.scratch.opening_policies.is_empty());
        self.runtime
            .scratch
            .opening_policies
            .push_back((actor, OpeningPolicy::Cards(policies)));
    }

    #[cfg(feature = "native-replay")]
    pub fn request_opening_policy_slots(
        &mut self,
        actor: PlayerId,
        add: Vec<crate::state::PolicyPlacement>,
    ) {
        assert!(self.runtime.scratch.opening_policies.is_empty());
        self.runtime
            .scratch
            .opening_policies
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
        assert!(self.runtime.scratch.opening_policies.is_empty());
        self.runtime
            .scratch
            .opening_policies
            .push_back((actor, OpeningPolicy::Government(government)));
        if !slots.is_empty() {
            self.runtime
                .scratch
                .opening_policies
                .push_back((actor, OpeningPolicy::Slots(slots)));
        }
    }

    #[cfg(feature = "native-replay")]
    pub fn check_opening_policies(&self) -> Result<(), CommandError> {
        if let Some((actor, cmd)) = self.runtime.scratch.opening_policies.front() {
            cmd.prepare(self.world(), *actor)?;
            return Err(CommandError::Rule(
                "policy request did not run during activation".into(),
            ));
        }
        Ok(())
    }

    /// Initialize a new scenario. Resuming a snapshot must never repeat setup draws.
    pub fn from_parts(rules: Arc<CompiledRules>, mut state: GameState) -> Self {
        state.content = rules.content;
        let mut context = SimRuntime::setup();
        let mut w = state.world_with_rules(&rules, &mut context);
        if w.state().pantheon_founder().is_none() {
            progression::religion::select_pantheon_founder(&mut w);
        }
        progression::research::initialize(&mut w);
        progression::great_people::initialize(&mut w);
        Self::attach(rules, state)
    }

    pub fn from_snapshot(state: GameState) -> Self {
        Self::attach(state.content.compiled().clone(), state)
    }

    fn attach(rules: Arc<CompiledRules>, state: GameState) -> Self {
        let runtime = SimRuntime::live(&state, &rules);
        Self {
            rules,
            state,
            runtime,
            verify_runtime: false,
            reconciled: false,
            #[cfg(feature = "native-replay")]
            external_ai: false,
            #[cfg(feature = "native-replay")]
            finished_orders: None,
            #[cfg(feature = "native-replay")]
            automation_cursor: (0, None),
            #[cfg(feature = "native-replay")]
            initial_danger: None,
        }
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
                    && progression::great_people::prepare(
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
