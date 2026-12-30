//! Shared execution, turn barriers and runtime settlement.
use super::{Command, CommandReport};
use crate::combat;
use crate::engine::{CommandError, GameEvent, Simulator};
use c6_core::PlayerId;

// Cities::DoSetTurnComplete clears unassigned overflow on forced human
// turn completion, before deactivation. Paused builds keep their investment.
pub(super) fn clear_unassigned_overflow(world: &mut crate::WorldMut<'_>, actor: PlayerId) {
    let player = world.state().players().get(actor).unwrap();
    if player.human_difficulty.is_none() {
        return;
    }
    for i in 0..player.cities.len() {
        let id = world.state().players().get(actor).unwrap().cities[i];
        if world.state().cities().get(id).is_some_and(|city| {
            city.queue.is_empty() && (city.production_overflow != 0 || city.overflow_fraction != 0)
        }) {
            world.edit_city(id, |city| {
                city.production_overflow = 0;
                city.overflow_fraction = 0;
            });
        }
    }
}

impl Simulator {
    pub(super) fn launch_or_hold(&mut self, actor: PlayerId, strike: combat::weapons::Strike) {
        let mut world = self.world_mut();
        if let combat::weapons::Launcher::Unit(id) = strike.launcher
            && world.state().units().get(id).unwrap().movement.is_zero()
        {
            world.edit_unit(id, |u| {
                u.standing_order = crate::state::StandingOrder::HeldStrike {
                    device: strike.device,
                    plot: strike.target,
                }
            });
            return;
        }
        combat::weapons::apply(&mut world, actor, strike);
    }

    pub(super) fn awaiting_barbarian_research(&self, actor: PlayerId) -> bool {
        self.state.active_player() == actor
            && self.state.players().get(actor).is_some_and(|p| {
                p.kind == crate::state::PlayerKind::Barbarian
                    && p.research_reports
                        .iter()
                        .any(|report| report.activation_grant)
            })
    }

    pub(super) fn resume_barbarians(&mut self, actor: PlayerId) {
        self.world_mut()
            .player_mut(actor)
            .unwrap()
            .research_reports
            .clear();
        self.continue_activation(actor);
    }

    /// Validate `command` against `&GameState` without mutating anything.
    pub fn validate(&self, actor: PlayerId, command: &Command) -> Result<(), CommandError> {
        Dispatch {
            actor,
            command,
            access: Access::Check(self),
        }
        .order()
    }

    /// Validate the order before applying it and settling command effects.
    /// An error leaves the simulation unchanged.
    pub fn execute(
        &mut self,
        actor: PlayerId,
        command: Command,
    ) -> Result<CommandReport, CommandError> {
        self.execute_with_draws(actor, command, None)
    }
    pub(super) fn execute_with_draws(
        &mut self,
        actor: PlayerId,
        command: Command,
        cursor: Option<c6_core::StockRng>,
    ) -> Result<CommandReport, CommandError> {
        Dispatch {
            actor,
            command: &command,
            access: Access::Run(self, cursor),
        }
        .order()?;
        let mut events = self.runtime.take_events();
        // A transfer or turn advance can update cities and villages of other seats.
        events.retain(|event| match event {
            GameEvent::DisasterNotice(notice) => notice.recipient == actor,
            GameEvent::VolcanoActivityNotice { recipient, .. }
            | GameEvent::EruptionNotice { recipient, .. }
            | GameEvent::WeatherNotice { recipient, .. }
            | GameEvent::FloodNotice { recipient, .. }
            | GameEvent::FloodAvoided { recipient, .. }
            | GameEvent::CulturalDominanceNotice { recipient, .. }
            | GameEvent::CultureVictorySoon { recipient, .. } => *recipient == actor,
            GameEvent::VillageReward(reward) => reward.player == actor,
            GameEvent::CityPlot(report) => report.player == actor,
            GameEvent::CityUnpowered { owner, .. } => *owner == actor,
            GameEvent::Bankruptcy { player, .. }
            | GameEvent::CoastalFloodMitigated { player, .. }
            | GameEvent::NewBarbarianCamp { player, .. }
            | GameEvent::SpyEscapeRequired { player, .. }
            | GameEvent::SpyMissionResolved { player, .. }
            | GameEvent::ResearchBoosted { player, .. }
            | GameEvent::CityLosingLoyalty { player, .. }
            | GameEvent::ArtifactChoiceRequired { player }
            | GameEvent::EnterpriseOpportunity { player, .. }
            | GameEvent::TradeRouteAvailable { player }
            | GameEvent::NegativeResourceRate { player, .. }
            | GameEvent::ResourceDiscovered { player, .. }
            | GameEvent::Government { player, .. } => *player == actor,
            GameEvent::Builder(report) => report.player == actor,
            GameEvent::CityPopulation(report) => report.player == actor,
            GameEvent::TradingPostCreated(report) => report.player == actor,
            GameEvent::CityReligion(report) => report.player == actor,
            GameEvent::CityGrowth(report) => report.player == actor,
            GameEvent::WonderNotice(report) => report.player == actor,
            // Outcomes used to reconcile simulations, including off-turn actions.
            GameEvent::Disaster(_)
            | GameEvent::ConcertPerformed { .. }
            | GameEvent::CityRebelled { .. }
            | GameEvent::CombatResolved { .. }
            | GameEvent::ProductionCompleted { .. }
            | GameEvent::TechCompleted { .. }
            | GameEvent::CivicCompleted { .. }
            | GameEvent::WarDeclared { .. }
            | GameEvent::PeaceMade { .. }
            | GameEvent::VictoryAchieved { .. }
            | GameEvent::UnitUpgraded { .. }
            | GameEvent::EraScoreAwarded { .. }
            | GameEvent::ProductionCredited { .. } => true,
        });
        Ok(CommandReport { events })
    }

    pub(super) fn settle_order(&mut self, unit_order: bool) {
        if unit_order
            && self.reconciled
            && !self.verify_runtime
            && !self.runtime.output.supply_changed
            && !self.runtime.output.roster_changed
            && !self.runtime.output.eliminated
        {
            self.runtime.output.reset_changes();
        } else {
            self.finish_action();
        }
        // A disposition may give away the active player's only city.
        // Extended play can also resume on a seat lost during activation.
        let active = self.state.active_player();
        if self.state.phase() != crate::state::Phase::Finished
            && self.state.players().get(active).is_some_and(|p| !p.alive)
        {
            self.advance_roster(active);
        }
    }
}

pub(super) struct Dispatch<'a> {
    pub(super) actor: PlayerId,
    pub(super) command: &'a Command,
    access: Access<'a>,
}

enum Access<'a> {
    Check(&'a Simulator),
    Run(&'a mut Simulator, Option<c6_core::StockRng>),
}

impl<'a> Dispatch<'a> {
    pub(super) fn sim(&self) -> &Simulator {
        match &self.access {
            Access::Check(sim) => sim,
            Access::Run(sim, ..) => sim,
        }
    }

    // Only a validated order advances the RNG.
    pub(super) fn commit(self) -> Option<(&'a mut Simulator, bool)> {
        let Access::Run(sim, cursor) = self.access else {
            return None;
        };
        let pending = sim.awaiting_barbarian_research(self.actor);
        sim.begin_order(self.actor, self.command, cursor, pending);
        Some((sim, pending))
    }

    pub(super) fn apply(self, f: impl FnOnce(&mut Simulator)) -> Result<(), CommandError> {
        let (actor, command) = (self.actor, self.command);
        if let Some((sim, pending)) = self.commit() {
            f(sim);
            if pending {
                sim.resume_barbarians(actor);
            } else {
                sim.settle_order(matches!(command, Command::Movement(m) if m.is_unit_order()));
            }
        }
        Ok(())
    }
    pub(super) fn edit(self, f: impl FnOnce(&mut crate::WorldMut<'_>)) -> Result<(), CommandError> {
        self.apply(|sim| f(&mut sim.world_mut()))
    }
}
impl Simulator {
    fn begin_order(
        &mut self,
        actor: PlayerId,
        command: &Command,
        cursor: Option<c6_core::StockRng>,
        pending: bool,
    ) {
        self.runtime.output.clear();
        #[cfg(feature = "native-replay")]
        self.runtime.scratch.spawn_draws.clear();
        if let Some(cursor) = cursor {
            *self.world_mut().gameplay_rng() = cursor;
        }
        // An in-turn discovery also asks Research for an exclusive choice.
        // Consume its signals only after validation. The units already have
        // their movement budgets and camps have already acted this turn.
        if !pending
            && matches!(
                command,
                Command::Progression(
                    super::ProgressionOrder::ChooseTech { .. }
                        | super::ProgressionOrder::QueueTech { .. }
                )
            )
            && self.state.players().get(actor).is_some_and(|p| {
                p.kind == crate::state::PlayerKind::Barbarian && !p.research_reports.is_empty()
            })
        {
            self.world_mut()
                .player_mut(actor)
                .unwrap()
                .research_reports
                .clear();
        }

        if let Some(id) = command.operation_issuer()
            && self
                .state
                .units()
                .get(id)
                .is_some_and(|u| u.standing_order != crate::state::StandingOrder::None)
        {
            crate::movement::orders::clear(&mut self.world_mut(), id, true);
        }
    }
}
