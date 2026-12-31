//! Shared validation and command execution.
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
            world.set_city_production_overflow(id, 0, 0);
        }
    }
}

impl crate::WorldMut<'_> {
    pub(super) fn launch_or_hold(&mut self, actor: PlayerId, strike: combat::weapons::Strike) {
        let world = self;
        if let combat::weapons::Launcher::Unit(id) = strike.launcher
            && world.state().units().get(id).unwrap().movement.is_zero()
        {
            world.set_unit_orders(
                id,
                crate::state::UnitOrders::held(crate::state::UnitOperation::Strike {
                    device: strike.device,
                    plot: strike.target,
                }),
            );
            return;
        }
        combat::weapons::apply(world, actor, strike);
    }
}
impl Simulator {
    /// Validate `command` against `&GameState` without mutating anything.
    pub fn validate(&self, actor: PlayerId, command: &Command) -> Result<(), CommandError> {
        Dispatch {
            actor,
            command,
            access: Access::Check(self.state()),
        }
        .order()
        .map(drop)
    }

    /// Apply a command. For unit operations, success means the unit accepted
    /// the request. Use [Self::submit_operation] to check whether it started.
    pub fn execute(&mut self, actor: PlayerId, command: Command) -> Result<(), CommandError> {
        self.execute_with_draws(actor, command, None, None)
    }

    pub(super) fn execute_with_draws(
        &mut self,
        actor: PlayerId,
        command: Command,
        cursor: Option<c6_core::StockRng>,
        ballot: Option<Box<crate::state::research::Ballot>>,
    ) -> Result<(), CommandError> {
        self.apply_step(actor, command, cursor, ballot)?;
        self.advance_to_decisions()
    }

    /// Execute one command, stopping at the handoff before the next player's
    /// opening. Use `activate_selected` when the phase is `Starting`.
    pub fn step(&mut self, actor: PlayerId, command: Command) -> Result<(), CommandError> {
        self.apply_step(actor, command, None, None).map(drop)
    }

    /// Replace the unit's current operation and report whether the new one
    /// started. A failed start after spending movement can be retried once
    /// next turn. Another request replaces that pending operation.
    pub fn submit_operation(
        &mut self,
        actor: PlayerId,
        command: Command,
    ) -> Result<bool, CommandError> {
        if command.operation(self.state()).is_none() {
            return Err("expected unit operation".into());
        }
        self.apply_step(actor, command, None, None)
    }

    fn apply_step(
        &mut self,
        actor: PlayerId,
        command: Command,
        cursor: Option<c6_core::StockRng>,
        ballot: Option<Box<crate::state::research::Ballot>>,
    ) -> Result<bool, CommandError> {
        let started = Dispatch {
            actor,
            command: &command,
            access: Access::Run(self, cursor, ballot),
        }
        .order()?;
        // Turn changes and voting perform their own victory and roster checks.
        match &command {
            Command::EndTurn | Command::ForceEndTurn | Command::Vote(_) | Command::OneMoreTurn => {
                ()
            }
            _ => self.finish_command(matches!(command,Command::Movement(m) if m.is_unit_order())),
        }
        Ok(started)
    }

    pub(super) fn finish_command(&mut self, unit_order: bool) {
        if unit_order
            && self.reconciled
            && self.runtime.changes.supply.is_empty()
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
    Check(&'a crate::state::GameState),
    Nested(crate::WorldMut<'a>),
    Run(
        &'a mut Simulator,
        Option<c6_core::StockRng>,
        Option<Box<crate::state::research::Ballot>>,
    ),
}

impl<'a> Dispatch<'a> {
    pub(super) fn state(&self) -> &crate::state::GameState {
        match &self.access {
            Access::Check(s) => s,
            Access::Run(sim, ..) => sim.state(),
            Access::Nested(w) => w.state(),
        }
    }
    pub(super) fn checking(&self) -> bool {
        matches!(self.access, Access::Check(_))
    }
    pub(super) fn execute_domain(
        world: crate::WorldMut<'_>,
        actor: PlayerId,
        command: &Command,
    ) -> Result<(), CommandError> {
        Dispatch {
            actor,
            command,
            access: Access::Nested(world),
        }
        .domain()
    }
    pub(super) fn nested(&self) -> bool {
        matches!(self.access, Access::Nested(_))
    }

    // Turn changes and votes are top-level actions.
    pub(super) fn commit(self) -> Option<&'a mut Simulator> {
        let Access::Run(sim, cursor, ballot) = self.access else {
            return None;
        };
        sim.runtime.changes = Default::default();
        if let Some(ballot) = ballot {
            sim.world_mut().set_research_ballot(self.actor, ballot);
        }
        if let Some(cursor) = cursor {
            sim.world_mut().set_gameplay_rng(cursor);
        }
        Some(sim)
    }
    pub(super) fn world(self) -> Option<crate::WorldMut<'a>> {
        let w = match self.access {
            Access::Nested(w) => w,
            _ => self.commit()?.world_mut(),
        };
        Some(w)
    }
}

impl crate::WorldMut<'_> {
    pub(crate) fn issue(&mut self, actor: PlayerId, command: Command) -> Result<(), CommandError> {
        Dispatch {
            actor,
            command: &command,
            access: Access::Nested(self.reborrow()),
        }
        .order()
        .map(drop)
    }
}
