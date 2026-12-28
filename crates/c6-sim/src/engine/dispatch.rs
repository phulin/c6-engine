//! Shared execution, turn barriers and runtime settlement.
use super::{Command, CommandReport, commands::Plan};
use crate::engine::{CommandError, GameEvent, Simulator};
use crate::{combat, diplomacy, progression};
use c6_core::PlayerId;

impl Simulator {
    pub(super) fn launch_or_hold(
        &mut self,
        actor: PlayerId,
        strike: combat::weapons::Strike,
        events: &mut Vec<GameEvent>,
    ) {
        let mut world = self.state.world_mut(&mut self.deltas);
        if let combat::weapons::Launcher::Unit(id) = strike.launcher
            && world.state().units().get(id).unwrap().movement.is_zero()
        {
            world.edit_unit(id, |u| {
                u.standing_order = c6_state::StandingOrder::HeldStrike {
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
            &self.runtime,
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

    /// Validate `command` against `&GameState` without mutating anything.
    pub fn validate(&self, actor: PlayerId, command: &Command) -> Result<(), CommandError> {
        self.prepare(actor, command).map(|_| ())
    }

    /// Atomically validate, apply, settle events, reconcile invariants, sync `SimRuntime`,
    /// and check victory. Guaranteed zero state mutation on `Err`.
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
        let plan = self.prepare(actor, &command)?;
        self.deltas.clear();
        if let Some(cursor) = cursor {
            *self.state.world_mut(&mut self.deltas).gameplay_rng() = cursor;
        }
        let mut events = Vec::new();
        if let Some(id) = command.operation_issuer()
            && self
                .state
                .units()
                .get(id)
                .is_some_and(|u| u.standing_order != c6_state::StandingOrder::None)
        {
            crate::movement::orders::clear(&mut self.state.world_mut(&mut self.deltas), id, true);
        }

        let unit_order = matches!(&plan, Plan::Movement(order) if order.can_sync_spatial());
        match plan {
            Plan::Movement(p) => self.apply_movement(actor, p, &mut events),
            Plan::Combat(p) => self.apply_combat(actor, p, &mut events),
            Plan::Unit(p) => self.apply_unit(actor, p, &mut events),
            Plan::City(p) => self.apply_city(actor, p, &mut events),
            Plan::Progression(p) => self.apply_progression(actor, p, &mut events),
            Plan::Religion(p) => self.apply_religion(actor, p),
            Plan::Culture(p) => self.apply_culture(actor, p, &mut events),
            Plan::Diplomacy(p) => self.apply_diplomacy(actor, p, &mut events),
            Plan::Raid(p) => self.apply_raid(p),
            Plan::GreatPerson(order) => progression::great_people::apply(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                order,
            ),
            Plan::Launch(strike) => self.launch_or_hold(actor, strike, &mut events),
            Plan::Air(plan) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                combat::air::apply(&self.rules, &mut world, plan);
            }
            Plan::Espionage(order) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                crate::espionage::apply(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    actor,
                    order,
                    &mut events,
                );
            }
            Plan::GreatWork(order) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::works::apply(&self.rules, &mut world, order);
            }
            Plan::Congress(op) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::congress::operations::apply(&mut world, actor, op, &mut events);
            }
            Plan::EndCongress => {
                self.continue_session(&mut events);
                return Ok(CommandReport { events });
            }
            Plan::Vote(vote) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::congress::cast(&mut world, actor, vote);
                // Reconcile before selecting the next voter or tallying.
                // An eliminated seat cannot hold the session open.
                self.settle_after_action(&mut events);
                if self.state.phase() != c6_state::Phase::Finished {
                    self.continue_session(&mut events);
                }
                return Ok(CommandReport { events });
            }
            Plan::Deal(plan) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::deals::apply(&self.rules, self.stock_ids, &mut world, plan, &mut events);
            }
            Plan::OneMoreTurn => {
                self.state
                    .world_mut(&mut self.deltas)
                    .set_phase(c6_state::Phase::Decisions);
                events.push(GameEvent::ExtendedPlay { player: actor });
                if !self.state.congress().agenda.is_empty() {
                    self.continue_session(&mut events);
                    return Ok(CommandReport { events });
                }
            }
            Plan::ConsiderGovernors | Plan::ConsiderEnvoys => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let mut player = world.player_mut(actor).unwrap();
                if matches!(plan, Plan::ConsiderGovernors) {
                    player.consider_governors();
                } else {
                    player.set_envoys_considered(true);
                }
            }
            Plan::EndTurn { forced } => {
                // Cities::DoSetTurnComplete clears only unassigned overflow,
                // before deactivation. Paused builds keep their investment.
                let player = self.state.players().get(actor).unwrap();
                if forced && player.human_difficulty.is_some() {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    for i in 0..world.state().players().get(actor).unwrap().cities.len() {
                        let id = world.state().players().get(actor).unwrap().cities[i];
                        if world.state().cities().get(id).is_some_and(|city| {
                            city.queue.is_empty()
                                && (city.production_overflow != 0 || city.overflow_fraction != 0)
                        }) {
                            world.edit_city(id, |city| {
                                city.production_overflow = 0;
                                city.overflow_fraction = 0;
                            });
                        }
                    }
                }
                self.finish_activation(actor, &mut events);
                return Ok(CommandReport { events });
            }
        }

        // A pure displacement or change of orders cannot alter victory or
        // elimination. Captures, village rewards and cold loads still reconcile.
        if unit_order
            && self.reconciled
            && !self.verify_runtime
            && self.deltas.entries().iter().all(|d| {
                matches!(
                    d,
                    c6_state::Delta::UnitChanged { .. } | c6_state::Delta::UnitMoved { .. }
                )
            })
        {
            self.resolve_arrivals();
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
            self.publish_sight();
            if self.deltas.dirty().has(c6_state::DirtyMask::AMENITIES) {
                // Sight callbacks crossed into diplomacy, research or
                // ownership. Finish the same settlement as a cold move.
                self.settle_after_action(&mut events);
            } else {
                self.runtime.sync_spatial(&self.state, &mut self.deltas);
                super::turn::income::report_progress(
                    &mut self.state.world_mut(&mut self.deltas),
                    &mut events,
                );
                self.deltas.clear();
            }
        } else {
            self.settle_after_action(&mut events);
        }
        // A disposition may give away the active player's only city.
        // Extended play can also resume on a seat lost during activation.
        let active = self.state.active_player();
        if self.state.phase() != c6_state::Phase::Finished
            && self.state.players().get(active).is_some_and(|p| !p.alive)
        {
            self.advance_roster(active, &mut events);
        }
        Ok(CommandReport { events })
    }
}
