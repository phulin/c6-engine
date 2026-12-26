use crate::engine::{CommandError, GameEvent, Simulator};
use crate::{economy, movement};
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_state::StandingOrder;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MovementOrder {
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
    FortifyUnit {
        unit: UnitId,
    },
    SkipUnit {
        unit: UnitId,
    },
    /// Transfer an eligible unit between cities or to a naval district.
    TransferToCity {
        unit: UnitId,
        to: PlotId,
    },
    Jump {
        unit: UnitId,
        to: PlotId,
    },
}

pub(in crate::engine) enum Plan {
    Jump(crate::movement::StepPlan),
    Escort(UnitId, Option<UnitId>),
    Swap([movement::StepPlan; 2]),
    Move(movement::StepPlan),
    Transfer(movement::transfer::Transfer),
    MoveTo {
        unit: UnitId,
        destination: PlotId,
        steps: Vec<c6_state::game::Waypoint>,
    },
    Fortify(UnitId),
    Skip(UnitId),
}

impl Plan {
    pub(in crate::engine) fn can_sync_spatial(&self) -> bool {
        matches!(
            self,
            Self::Transfer(_)
                | Self::Jump(_)
                | Self::Move(_)
                | Self::MoveTo { .. }
                | Self::Skip(_)
                | Self::Fortify(_)
                | Self::Swap(_)
        )
    }
}

impl Simulator {
    pub(in crate::engine) fn prepare_movement(
        &self,
        actor: PlayerId,
        command: &MovementOrder,
    ) -> Result<Plan, CommandError> {
        match command {
            MovementOrder::Escort { guard, charge } => {
                if !movement::can_escort(&self.rules, &self.state, actor, *guard, *charge) {
                    return Err(movement::MoveError::InvalidEscort.into());
                }
                Ok(Plan::Escort(*guard, Some(*charge)))
            }
            MovementOrder::BreakEscort { unit } => {
                if !self
                    .state
                    .units()
                    .get(*unit)
                    .is_some_and(|u| u.owner == actor && u.escort.is_some())
                {
                    return Err(movement::MoveError::InvalidEscort.into());
                }
                Ok(Plan::Escort(*unit, None))
            }
            MovementOrder::SwapUnits { first, second } => Ok(Plan::Swap(movement::prepare_swap(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *first,
                *second,
            )?)),
            MovementOrder::CrossTunnel { unit, to } => {
                Ok(Plan::Move(movement::infrastructure::crossing(
                    &self.rules,
                    &self.state,
                    &self.runtime,
                    actor,
                    *unit,
                    *to,
                )?))
            }
            MovementOrder::TransferToCity { unit, to } => {
                Ok(Plan::Transfer(movement::transfer::prepare(
                    &self.rules,
                    &self.state,
                    &self.runtime,
                    actor,
                    *unit,
                    *to,
                )?))
            }
            MovementOrder::MoveUnit { unit, to } => Ok(Plan::Move(movement::prepare_step(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *unit,
                *to,
            )?)),
            MovementOrder::MoveTo { unit, destination }
            | MovementOrder::MoveVia {
                unit, destination, ..
            } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor {
                    return Err(CommandError::Rule("unit not owned".into()));
                }
                if self.rules.unit(u.kind).flags.is_trader
                    && economy::trade::is_active_trader(&self.state, *unit)
                {
                    return Err(CommandError::Rule("trader is on an active route".into()));
                }
                if self.rules.unit(u.kind).domain == c6_rules::Domain::Air {
                    return Err(CommandError::Rule("aircraft must rebase".into()));
                }
                if destination.index() >= self.state.board().plot_count() {
                    return Err(CommandError::Rule("invalid plot".into()));
                }
                let mut steps = Vec::new();
                if let MovementOrder::MoveVia { via, .. } = command {
                    let g = self.state.board().geometry();
                    if via.len() >= g.plot_count() {
                        return Err(CommandError::Rule("route too long".into()));
                    }
                    let mut from = u.plot;
                    for &plot in via.iter().chain(std::iter::once(destination)) {
                        if plot.index() >= g.plot_count() || plot == from {
                            return Err(CommandError::Rule("invalid waypoint".into()));
                        }
                        steps.push(c6_state::game::Waypoint {
                            plot,
                            turn: self.state.turn(),
                            tunnel: !g.is_adjacent(from, plot),
                        });
                        from = plot;
                    }
                    steps.reverse();
                }
                Ok(Plan::MoveTo {
                    steps,
                    unit: *unit,
                    destination: *destination,
                })
            }
            MovementOrder::FortifyUnit { unit } => {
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
            MovementOrder::SkipUnit { unit } => {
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
            MovementOrder::Jump { unit, to } => {
                movement::prepare_jump(&self.rules, &self.state, &self.runtime, actor, *unit, *to)
                    .map(Plan::Jump)
                    .map_err(|m| CommandError::Move(m.into()))
            }
        }
    }

    pub(in crate::engine) fn apply_movement(
        &mut self,
        actor: PlayerId,
        plan: Plan,
        events: &mut Vec<GameEvent>,
    ) {
        match plan {
            Plan::Escort(id, other) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(other) = other {
                    world.link_escort(id, other);
                } else {
                    world.break_escort(id);
                }
            }
            Plan::Swap(steps) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                for step in steps {
                    movement::move_and_spend(&self.rules, &mut world, step);
                    let cleared_camp = crate::world::barbarians::enter_camp(
                        &self.rules,
                        &mut world,
                        step.to,
                        step.unit,
                    );
                    world.edit_unit(step.unit, |u| u.standing_order = StandingOrder::None);
                    events.push(GameEvent::UnitMoved {
                        unit: step.unit,
                        from: step.from,
                        to: step.to,
                    });
                    if movement::villages::enter(&self.rules, &mut world, step.to, step.unit) {
                        events.push(GameEvent::VillageClaimed {
                            player: actor,
                            plot: step.to,
                        });
                    }
                    if cleared_camp {
                        events.push(GameEvent::CampCleared {
                            player: actor,
                            plot: step.to,
                        });
                    }
                }
            }
            Plan::Transfer(plan) => {
                plan.apply(&mut self.state.world_mut(&mut self.deltas));
                events.push(GameEvent::UnitMoved {
                    unit: plan.unit,
                    from: plan.from,
                    to: plan.to,
                });
            }
            Plan::Move(step) | Plan::Jump(step) => {
                let outcome = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    if matches!(plan, Plan::Jump(_)) {
                        world.break_escort(step.unit);
                        world.edit_unit(step.unit, |u| u.standing_order = StandingOrder::None);
                    }
                    movement::apply_step(&self.rules, &mut world, &self.runtime, step)
                };
                events.push(GameEvent::UnitMoved {
                    unit: step.unit,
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
            }
            Plan::MoveTo {
                unit,
                destination,
                steps,
            } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    world.edit_unit(unit, |u| {
                        u.standing_order = StandingOrder::MoveTo {
                            destination,
                            allow_attack: false,
                        };
                    });
                    world.set_waypoints(unit, steps);
                }
                self.advance_unit_move_to(actor, unit, events);
            }
            Plan::Fortify(unit) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| {
                    u.standing_order = StandingOrder::Fortify;
                    u.movement = MovementPoints::ZERO;
                    // Waiting preserves whether this unit already acted.
                });
            }
            Plan::Skip(unit) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| {
                    u.standing_order = StandingOrder::Skip;
                    // Waiting preserves whether this unit already acted.
                });
            }
        }
    }
}
