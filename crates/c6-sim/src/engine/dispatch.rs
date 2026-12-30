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
    pub(super) fn launch_or_hold(
        &mut self,
        actor: PlayerId,
        strike: combat::weapons::Strike,
        events: &mut Vec<GameEvent>,
    ) {
        let mut world = self.state.live_world(&self.rules, &mut self.runtime);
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
        let intercepted = combat::weapons::apply(
            &self.rules,
            self.stock_ids,
            &mut world,
            actor,
            strike,
            events,
        );
        events.push(GameEvent::DeviceLaunched {
            player: actor,
            strike,
            intercepted,
        });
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

    fn resume_barbarians(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        self.world_mut()
            .player_mut(actor)
            .unwrap()
            .clear_research_reports();
        self.continue_activation(actor, events);
    }

    // Direct callers may skip the NPC's choice. Their first unit order
    // needs validation against refreshed units and newly occupied plots.
    // Stage only this exceptional path so an invalid order remains atomic.
    fn direct_barbarian_order(
        &self,
        actor: PlayerId,
        command: &Command,
        cursor: Option<c6_core::StockRng>,
    ) -> Option<(Simulator, Vec<GameEvent>)> {
        use super::ProgressionOrder;
        if !self.awaiting_barbarian_research(actor)
            || matches!(
                command,
                Command::EndTurn
                    | Command::ForceEndTurn
                    | Command::Progression(
                        ProgressionOrder::ChooseTech { .. } | ProgressionOrder::QueueTech { .. }
                    )
            )
        {
            return None;
        }
        let mut staged = Self::from_parts(self.rules.clone(), self.stock_ids, self.snapshot())
            .with_runtime_verification(self.verify_runtime);
        // A successful direct order replaces the simulator with this copy.
        // Subsequent seats must still get their orders from the recording.
        #[cfg(feature = "native-replay")]
        {
            staged.external_ai = self.external_ai;
            staged.finished_orders = self.finished_orders;
            staged.initial_danger = self.initial_danger.clone();
            staged.opening_policies = self.opening_policies.clone();
        }
        let mut events = Vec::new();
        if let Some(cursor) = cursor {
            *staged.world_mut().gameplay_rng() = cursor;
        }
        staged.resume_barbarians(actor, &mut events);
        Some((staged, events))
    }

    /// Validate `command` against `&GameState` without mutating anything.
    pub fn validate(&self, actor: PlayerId, command: &Command) -> Result<(), CommandError> {
        self.validate_with_draws(actor, command, None)
    }

    pub(super) fn validate_with_draws(
        &self,
        actor: PlayerId,
        command: &Command,
        cursor: Option<c6_core::StockRng>,
    ) -> Result<(), CommandError> {
        if let Some((staged, _)) = self.direct_barbarian_order(actor, command, cursor) {
            return Dispatch::Check(&staged).order(actor, command);
        }
        Dispatch::Check(self).order(actor, command)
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
        let mut report = self.execute_order(actor, command, cursor)?;
        #[cfg(feature = "native-replay")]
        if self.external_ai {
            self.record_progression_responses(&report.events);
        }
        // A transfer or turn advance can update cities and villages of other seats.
        report.events.retain(|event| match event {
            GameEvent::VillageReward(reward) => reward.player == actor,
            GameEvent::CityPlot(report) => report.player == actor,
            GameEvent::ResearchBoosted { player, .. }
            | GameEvent::CityLosingLoyalty { player, .. }
            | GameEvent::ArtifactChoiceRequired { player }
            | GameEvent::EnterpriseOpportunity { player, .. }
            | GameEvent::TradeRouteAvailable { player }
            | GameEvent::NegativeResourceRate { player, .. }
            | GameEvent::ResourceConsumed { player, .. }
            | GameEvent::ResourceDiscovered { player, .. }
            | GameEvent::Government { player, .. } => *player == actor,
            GameEvent::Builder(report) => report.player == actor,
            GameEvent::CityPopulation(report) => report.player == actor,
            GameEvent::TradingPostCreated(report) => report.player == actor,
            GameEvent::CityReligion(report) => report.player == actor,
            GameEvent::CityGrowth(report) => report.player == actor,
            GameEvent::WonderNotice(report) => report.player == actor,
            _ => true,
        });
        Ok(report)
    }

    fn execute_order(
        &mut self,
        actor: PlayerId,
        command: Command,
        cursor: Option<c6_core::StockRng>,
    ) -> Result<CommandReport, CommandError> {
        if let Some((mut staged, mut events)) = self.direct_barbarian_order(actor, &command, cursor)
        {
            events.extend(staged.execute(actor, command)?.events);
            *self = staged;
            return Ok(CommandReport { events });
        }
        let pending = self.awaiting_barbarian_research(actor);

        let mut events = Vec::new();
        Dispatch::Execute {
            sim: self,
            events: &mut events,
            actor,
            command: &command,
            cursor,
        }
        .order(actor, &command)?;
        match command {
            Command::EndTurn | Command::ForceEndTurn => {
                if !self.state.congress().agenda.is_empty() {
                    self.continue_session(&mut events);
                } else {
                    if matches!(command, Command::ForceEndTurn) {
                        clear_unassigned_overflow(&mut self.world_mut(), actor);
                    }
                    if pending {
                        self.resume_barbarians(actor, &mut events);
                    }
                    self.finish_activation(actor, &mut events);
                }
                return Ok(CommandReport { events });
            }
            Command::Vote(_) => {
                // An eliminated seat cannot hold the session open.
                self.finish_action(&mut events);
                if self.state.phase() != crate::state::Phase::Finished {
                    self.continue_session(&mut events);
                }
                return Ok(CommandReport { events });
            }
            Command::OneMoreTurn if !self.state.congress().agenda.is_empty() => {
                self.continue_session(&mut events);
                return Ok(CommandReport { events });
            }
            _ => {}
        }
        let unit_order = matches!(&command, Command::Movement(order) if order.is_unit_order());
        if pending {
            self.resume_barbarians(actor, &mut events);
            return Ok(CommandReport { events });
        }
        if unit_order
            && self.reconciled
            && !self.verify_runtime
            && !self.runtime.output.supply_changed
            && !self.runtime.output.roster_changed
            && self.runtime.output.reports.sites.is_empty()
            && self.runtime.output.reports.eliminated.is_empty()
        {
            super::turn::income::report_progress(&mut self.world_mut(), &mut events);
            self.runtime.output.clear();
        } else {
            self.finish_action(&mut events);
        }
        // A disposition may give away the active player's only city.
        // Extended play can also resume on a seat lost during activation.
        let active = self.state.active_player();
        if self.state.phase() != crate::state::Phase::Finished
            && self.state.players().get(active).is_some_and(|p| !p.alive)
        {
            self.advance_roster(active, &mut events);
        }
        Ok(CommandReport { events })
    }
}

// A command validates against one shared borrow. Only the successful branch
// consumes the dispatch and receives write access, including the RNG cursor.
pub(super) enum Dispatch<'a> {
    Check(&'a Simulator),
    Execute {
        sim: &'a mut Simulator,
        events: &'a mut Vec<GameEvent>,
        actor: PlayerId,
        command: &'a Command,
        cursor: Option<c6_core::StockRng>,
    },
    Internal(&'a mut Simulator, &'a mut Vec<GameEvent>),
}
impl Dispatch<'_> {
    pub(super) fn sim(&self) -> &Simulator {
        match self {
            Self::Check(sim) => sim,
            Self::Execute { sim, .. } => sim,
            Self::Internal(sim, _) => sim,
        }
    }
    pub(super) fn apply(
        self,
        f: impl FnOnce(&mut Simulator, &mut Vec<GameEvent>),
    ) -> Result<(), CommandError> {
        match self {
            Self::Check(_) => {}
            Self::Internal(sim, events) => f(sim, events),
            Self::Execute {
                sim,
                events,
                actor,
                command,
                cursor,
            } => {
                sim.begin_order(actor, command, cursor, events);
                f(sim, events);
            }
        }
        Ok(())
    }
    pub(super) fn edit(
        self,
        f: impl FnOnce(&c6_rules::CompiledRules, &mut crate::WorldMut<'_>, &mut Vec<GameEvent>),
    ) -> Result<(), CommandError> {
        self.apply(|sim, events| {
            f(
                &sim.rules,
                &mut sim.state.live_world(&sim.rules, &mut sim.runtime),
                events,
            )
        })
    }
}
impl Simulator {
    fn begin_order(
        &mut self,
        actor: PlayerId,
        command: &Command,
        cursor: Option<c6_core::StockRng>,
        events: &mut Vec<GameEvent>,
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
        if !self.awaiting_barbarian_research(actor)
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
                .clear_research_reports();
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

        if let Some(report) = command.activation_report(&self.state) {
            events.push(report);
        }
    }
}
