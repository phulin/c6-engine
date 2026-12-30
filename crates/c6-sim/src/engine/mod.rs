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
#[cfg(test)]
pub(crate) use turn::income::opening_income;
mod validation;

pub use commands::{Command, CommandError, Obligation, Observation};

use crate::progression;
use crate::runtime::SimRuntime;
use crate::state::{GameState, PlayerKind};
use crate::world::MatchConfig;
use c6_core::PlayerId;
use c6_rules::CompiledRules;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamMatchError {
    CityStates(crate::CityStateSelectionError),
    Teams(crate::state::TeamSetupError),
}

/// High-throughput simulation host owning immutable `CompiledRules`, pure serializable
/// `GameState`, and non-serializable derived `SimRuntime`.
pub struct Simulator {
    rules: &'static CompiledRules,
    state: GameState,
    runtime: SimRuntime,
    reconciled: bool,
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
        let mut sim = Self::from_scenario(state);
        sim.initialize_match();
        Ok(sim)
    }

    /// Populate a custom map and start the first activation.
    pub fn from_map(
        mut state: GameState,
        cfg: MatchConfig,
        setup: crate::StockSetup<'_>,
        starts: &[c6_core::PlotId],
        opening_rng: c6_core::StockRng,
    ) -> Result<Self, TeamMatchError> {
        state.content = cfg.content;
        let mut context = SimRuntime::setup();
        let mut world = state.world_mut(&mut context);
        crate::world::populate_map(&mut world, cfg, setup, starts)?;
        if world.state().pantheon_founder().is_none() {
            progression::religion::select_pantheon_founder(&mut world);
        }
        *world.gameplay_rng() = opening_rng;
        let mut sim = Self::from_scenario(state);
        sim.initialize_match();
        Ok(sim)
    }

    pub fn from_scenario(mut state: GameState) -> Self {
        let mut context = SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if w.state().pantheon_founder().is_none() {
            progression::religion::select_pantheon_founder(&mut w);
        }
        progression::research::initialize(&mut w);
        progression::great_people::initialize(&mut w);
        Self::from_snapshot(state)
    }

    /// Rebuild runtime indexes without changing any saved state.
    pub fn from_snapshot(state: GameState) -> Self {
        let rules = state.content.compiled();
        let runtime = SimRuntime::live(&state, rules);
        Self {
            rules,
            state,
            runtime,
            reconciled: false,
        }
    }

    #[inline]
    pub fn rules(&self) -> &CompiledRules {
        self.rules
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
        self.state.world_with_rules(self.rules, &mut self.runtime)
    }
    pub fn world(&self) -> crate::World<'_> {
        crate::World::from_parts(self.rules, &self.state, &self.runtime)
    }
    pub fn runtime_mut(&mut self) -> &mut SimRuntime {
        &mut self.runtime
    }

    /// Snapshot the pure authoritative `GameState` (zero runtime state leaked).
    pub fn snapshot(&self) -> GameState {
        self.state.clone()
    }

    pub fn iter_obligations(&self, actor: PlayerId) -> impl Iterator<Item = Obligation> + '_ {
        iter_obligations(self.rules, &self.state, actor)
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
                    && progression::great_people::quote(rules, state, actor, class)?.can_recruit)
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
