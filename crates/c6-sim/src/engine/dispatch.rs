//! Shared execution, turn barriers and runtime settlement.
use super::Command;
use crate::combat;
use crate::engine::{CommandError, Simulator};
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
    pub fn execute(&mut self, actor: PlayerId, command: Command) -> Result<(), CommandError> {
        self.execute_with_draws(actor, command, None)
    }

    /// Collect only notices visible to the issuing player during this order.
    pub fn execute_with_notices(
        &mut self,
        actor: PlayerId,
        command: Command,
    ) -> Result<Vec<crate::Notice>, CommandError> {
        self.runtime.collect_notices_for(actor);
        let result = self.execute(actor, command);
        self.runtime.recipient = None;
        result.map(|_| self.runtime.take_notices())
    }

    pub(super) fn execute_with_draws(
        &mut self,
        actor: PlayerId,
        command: Command,
        cursor: Option<c6_core::StockRng>,
    ) -> Result<(), CommandError> {
        Dispatch {
            actor,
            command: &command,
            access: Access::Run(self, cursor),
        }
        .order()
    }

    pub(super) fn settle_order(&mut self, unit_order: bool) {
        if unit_order
            && self.reconciled
            && !self.runtime.changes.supply_changed
            && !self.runtime.changes.roster_changed
            && !self.runtime.changes.eliminated
        {
            self.runtime.changes = Default::default();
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
    pub(super) fn commit(self) -> Option<&'a mut Simulator> {
        let Access::Run(sim, cursor) = self.access else {
            return None;
        };
        sim.runtime.changes = Default::default();
        #[cfg(feature = "native-replay")]
        {
            sim.runtime.tech_choices = Default::default();
            sim.runtime.policy_choices = Default::default();
            sim.runtime.civic_choices.clear();
            sim.runtime.scratch.spawn_draws.clear();
        }
        if let Some(cursor) = cursor {
            *sim.world_mut().gameplay_rng() = cursor;
        }
        if let Some(id) = self.command.operation_issuer()
            && sim
                .state
                .units()
                .get(id)
                .is_some_and(|u| u.standing_order != crate::state::StandingOrder::None)
        {
            crate::movement::orders::clear(&mut sim.world_mut(), id, true);
        }
        Some(sim)
    }
    pub(super) fn apply(self, f: impl FnOnce(&mut Simulator)) -> Result<(), CommandError> {
        let command = self.command;
        if let Some(sim) = self.commit() {
            f(sim);
            sim.settle_order(matches!(command,Command::Movement(m) if m.is_unit_order()));
        }
        Ok(())
    }
    pub(super) fn edit(self, f: impl FnOnce(&mut crate::WorldMut<'_>)) -> Result<(), CommandError> {
        self.apply(|sim| f(&mut sim.world_mut()))
    }
}
