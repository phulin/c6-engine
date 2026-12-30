use crate::engine::dispatch::Dispatch;
use crate::engine::{CommandError, GameEvent, Simulator};
use crate::movement;
use crate::movement::search::MovementPolicy;
use crate::state::StandingOrder;
use c6_core::{PlayerId, PlotId, UnitId};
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
    /// XP2's unit-target handler completes without taking a path step.
    MoveToUnit {
        unit: UnitId,
        target: UnitId,
    },
    /// Wait for the specified unit to finish its current action.
    WaitFor {
        unit: UnitId,
        target: UnitId,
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
    Cancel {
        unit: UnitId,
    },
    Wake {
        unit: UnitId,
    },
    Sleep {
        unit: UnitId,
    },
    FortifyUntilHealed {
        unit: UnitId,
    },
    Alert {
        unit: UnitId,
    },
    AutomateExplore {
        unit: UnitId,
    },
    RestRepair {
        unit: UnitId,
    },
    /// MoveTo with XP2's attack flag. Starting in fog strips permission.
    AttackMove {
        unit: UnitId,
        destination: PlotId,
    },
    Airlift {
        unit: UnitId,
        to: PlotId,
    },
    Paradrop {
        unit: UnitId,
        to: PlotId,
    },
    /// Resolve AI stacking conflicts as one placement pass.
    DisperseStacks,
    /// XP2 tactical controller completes one unit's move without a hold.
    FinishMoves {
        unit: UnitId,
    },
    /// XP2 flag 0x1000 permits occupied goals on a future turn.
    ProjectedMove {
        /// XP2 0x1001 requires known intermediate tiles. Land units
        /// use 0x9001 and also avoid threatened water.
        known_only: bool,
        /// 0x9009 avoids exposed land as well (Standard 59405).
        avoid_land_danger: bool,
        unit: UnitId,
        destination: PlotId,
    },
    /// Exploratory MoveTo (0x40). Keep the arrival turn of each step
    /// so new sight can trigger a search to this turn's stop.
    ExploreTo {
        unit: UnitId,
        destination: PlotId,
        ignore_future_blockers: bool,
    },
}

impl MovementOrder {
    pub(in crate::engine) fn is_unit_order(&self) -> bool {
        !matches!(
            self,
            Self::Escort { .. } | Self::BreakEscort { .. } | Self::DisperseStacks
        )
    }
}

impl Dispatch<'_> {
    pub(in crate::engine) fn movement(
        self,
        actor: PlayerId,
        command: &MovementOrder,
    ) -> Result<(), CommandError> {
        let sim = self.sim();
        let (r, s) = (sim.rules(), &sim.state);
        let step = match *command {
            MovementOrder::FinishMoves { unit } => {
                if !movement::orders::can_finish_moves(r, s, actor, unit) {
                    return Err("unit cannot finish tactical movement".into());
                }
                return self.edit(|w, _| {
                    // The tactical controller sets ProcessedTurn separately.
                    // FinishMoves still refreshes the whole formation's moved flag.
                    movement::finish_preserving_activity(w, unit);
                });
            }
            MovementOrder::DisperseStacks => {
                if !movement::orders::needs_dispersion(sim.world(), actor) {
                    return Err("no AI stacking conflict".into());
                }
                return self.apply(|sim, events| sim.disperse_stacks(actor, events));
            }
            MovementOrder::Escort { guard, charge } => {
                if !movement::can_escort(r, s, actor, guard, charge) {
                    return Err(movement::MoveError::InvalidEscort.into());
                }
                return self.edit(|w, _| {
                    movement::change_escort(w, guard, Some(charge));
                });
            }
            MovementOrder::BreakEscort { unit } => {
                if !s
                    .units()
                    .get(unit)
                    .is_some_and(|u| u.owner == actor && u.escort.is_some())
                {
                    return Err(movement::MoveError::InvalidEscort.into());
                }
                return self.edit(|w, _| {
                    movement::change_escort(w, unit, None);

                    // ExitFormation::Start places the new solo formation at
                    // its current position. Merely unlinking (e.g. on death)
                    // does not do this. A completed fortify stays on sentry
                    // even when placement removes its defense bonus.
                    let u = w.state().units().get(unit).unwrap();
                    let plot = u.plot;
                    if u.standing_order == StandingOrder::Fortify && !u.has_pending_operation() {
                        w.edit_unit(unit, |u| u.standing_order = StandingOrder::Sentry);
                    }
                    w.move_formation(unit, plot);
                    movement::placement::finish_placement(w, unit);
                });
            }
            MovementOrder::SwapUnits { first, second } => {
                let movement::SwapPlan { units, steps } =
                    movement::prepare_swap_order(sim.world(), actor, first, second)?;
                return self.edit(|w, events| {
                    for (unit, step) in units.into_iter().zip(steps) {
                        // SwapUnits::Start wakes and clears both formations,
                        // including ships that detach during the exchange.
                        for member in w.state().escort_group(unit).members() {
                            movement::orders::clear(w, member, true);
                        }
                        let Some(step) = step else { continue };
                        let result = movement::apply_step(w, step);
                        events.push(GameEvent::UnitMoved {
                            unit: step.unit,
                            from: step.from,
                            to: step.to,
                        });
                        if result.claimed_village {
                            events.push(GameEvent::VillageClaimed {
                                player: actor,
                                plot: step.to,
                            });
                        }
                        if result.cleared_camp {
                            events.push(GameEvent::CampCleared {
                                player: actor,
                                plot: step.to,
                            });
                        }
                    }
                });
            }
            MovementOrder::TransferToCity { unit, to } => {
                let plan = movement::transfer::prepare(sim.world(), actor, unit, to)?;
                return self.edit(|w, events| {
                    plan.apply(w);
                    events.push(GameEvent::UnitMoved {
                        unit: plan.unit,
                        from: plan.from,
                        to: plan.to,
                    });
                });
            }
            MovementOrder::MoveToUnit { unit, target }
            | MovementOrder::WaitFor { unit, target } => {
                let waiting = matches!(command, MovementOrder::WaitFor { .. });
                if !movement::orders::can_target_unit(r, s, actor, unit, target, waiting) {
                    return Err("invalid unit operation target".into());
                }
                let order = if !s.units().get(unit).unwrap().movement.is_zero() {
                    StandingOrder::None
                } else if waiting {
                    StandingOrder::HeldWaitFor { target: target }
                } else {
                    StandingOrder::HeldMoveToUnit { target: target }
                };
                return self.edit(|w, _| {
                    w.edit_unit(unit, |u| u.standing_order = order);
                });
            }
            MovementOrder::AttackMove { unit, destination }
            | MovementOrder::MoveTo { unit, destination }
            | MovementOrder::ExploreTo {
                unit, destination, ..
            }
            | MovementOrder::ProjectedMove {
                unit, destination, ..
            }
            | MovementOrder::MoveVia {
                unit, destination, ..
            } => {
                if !movement::orders::can_move_to(r, s, actor, unit, destination) {
                    return Err("unit cannot queue this destination".into());
                }
                let mut steps = Vec::new();
                if let MovementOrder::MoveVia { via, .. } = command {
                    let g = s.board().geometry();
                    if via.len() >= g.plot_count() {
                        return Err("route too long".into());
                    }
                    let u = s.units().get(unit).unwrap();
                    let mut from = s.formation_plot(u);
                    let visible = &s.players().get(actor).unwrap().visible;
                    let mut boundary = false;
                    for &plot in via.iter().chain(std::iter::once(&destination)) {
                        if plot.index() >= g.plot_count() || plot == from {
                            return Err("invalid waypoint".into());
                        }
                        let hidden = !visible.contains(plot.index());
                        steps.push(crate::state::game::Waypoint {
                            unseen: hidden && (!boundary || plot == destination),
                            plot,
                            turn: s.turn(),
                            tunnel: !g.is_adjacent(from, plot),
                        });
                        boundary |= hidden;
                        from = plot;
                    }
                    steps.reverse();
                }
                let projection = match command {
                    MovementOrder::ExploreTo {
                        ignore_future_blockers,
                        ..
                    } => Some(MovementPolicy::explore(false, *ignore_future_blockers)),
                    MovementOrder::ProjectedMove {
                        known_only,
                        avoid_land_danger,
                        ..
                    } => Some(MovementPolicy::projected(*known_only, *avoid_land_danger)),
                    _ => None,
                };
                let allow_attack = matches!(command, MovementOrder::AttackMove { .. })
                    && s.players()
                        .get(actor)
                        .unwrap()
                        .visible
                        .contains(destination.index());
                return self.apply(|sim, events| {
                    let mut world = sim.world_mut();
                    world.edit_unit(unit, |u| {
                        u.avoid_capture = projection.is_some_and(MovementPolicy::avoids_capture);
                        u.standing_order = if u.movement.is_zero() {
                            StandingOrder::HeldMoveTo {
                                destination,
                                allow_attack,
                            }
                        } else {
                            StandingOrder::MoveTo {
                                destination,
                                allow_attack,
                            }
                        };
                    });
                    world.set_waypoints(unit, steps);
                    sim.advance_unit_move_to(actor, unit, false, projection, events);
                });
            }
            MovementOrder::Cancel { unit } => {
                if !movement::orders::can_cancel(s, actor, unit) {
                    return Err("no cancellable operation".into());
                }
                return self.edit(|w, _| {
                    movement::orders::clear(w, unit, false);
                });
            }
            MovementOrder::Wake { unit } => {
                if !movement::orders::can_wake(s, actor, unit) {
                    return Err("unit is not waiting".into());
                }
                return self.edit(|w, _| {
                    movement::orders::clear(w, unit, true);
                });
            }
            MovementOrder::AutomateExplore { unit } => {
                if !movement::exploration::can_automate_explore(sim.world(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                return self.apply(|sim, events| {
                    sim.world_mut().edit_unit(unit, |u| {
                        u.standing_order = if u.movement.is_zero() {
                            StandingOrder::HeldExplore
                        } else {
                            StandingOrder::AutomateExploration
                        };
                    });
                    sim.advance_exploration(actor, unit, events);
                });
            }
            MovementOrder::Alert { unit } => {
                if !movement::orders::can_alert(sim.world(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                return self.edit(|w, _| {
                    let r = w.rules();
                    w.edit_unit(unit, |u| movement::orders::alert(r, u));
                });
            }
            MovementOrder::FortifyUnit { unit } => {
                if !movement::orders::can_fortify(sim.world(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                return self.edit(|w, _| {
                    movement::orders::fortify(w, unit, false);
                });
            }
            MovementOrder::SkipUnit { unit } => {
                if !movement::orders::can_skip(sim.world(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                return self.edit(|w, _| {
                    w.edit_unit(unit, |u| {
                        u.standing_order = StandingOrder::Skip;
                        // Waiting preserves whether this unit already acted.
                    });
                });
            }
            MovementOrder::Sleep { unit } => {
                if !movement::orders::can_sleep(sim.world(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                return self.edit(|w, _| {
                    w.edit_unit(unit, |u| u.standing_order = StandingOrder::Sleep);
                });
            }
            MovementOrder::RestRepair { unit } => {
                if !movement::orders::can_rest_repair(sim.world(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                return self.edit(|w, _| {
                    w.edit_unit(unit, movement::orders::rest_repair);
                });
            }
            MovementOrder::FortifyUntilHealed { unit } => {
                if !movement::orders::can_heal(sim.world(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                return self.edit(|w, _| {
                    movement::orders::fortify(w, unit, true);
                });
            }
            MovementOrder::MoveUnit { unit, to } => {
                movement::prepare_step(sim.world(), actor, unit, to)?
            }
            MovementOrder::CrossTunnel { unit, to } => {
                movement::infrastructure::crossing(sim.world(), actor, unit, to)?
            }
            MovementOrder::Airlift { unit, to } | MovementOrder::Paradrop { unit, to } => {
                let lift = matches!(command, MovementOrder::Airlift { .. });
                let kind = if lift {
                    movement::airlift::Flight::Airlift
                } else {
                    movement::airlift::Flight::Paradrop
                };
                kind.prepare(sim.world(), actor, unit, to)?
            }
            MovementOrder::Jump { unit, to } => {
                movement::prepare_jump(sim.world(), actor, unit, to)
                    .map_err(|m| CommandError::Move(m.into()))?
            }
        };

        let ordinary = matches!(
            command,
            MovementOrder::MoveUnit { .. } | MovementOrder::CrossTunnel { .. }
        );
        let flight = matches!(
            command,
            MovementOrder::Airlift { .. } | MovementOrder::Paradrop { .. }
        );
        self.apply(|sim, events| {
            let outcome = {
                let mut world = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
                if matches!(
                    command,
                    MovementOrder::Jump { .. } | MovementOrder::Paradrop { .. }
                ) {
                    movement::change_escort(&mut world, step.unit, None);
                }
                if ordinary {
                    for id in world.state().escort_group(step.unit).members() {
                        movement::orders::clear(&mut world, id, true);
                    }
                } else {
                    world.edit_unit(step.unit, |u| u.standing_order = StandingOrder::None);
                }
                movement::resolve_step(&mut world, step, !flight)
            };
            if ordinary {
                sim.advance_teleports(step.unit);
            }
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
        })
    }
}

impl Simulator {
    // Placement is immediate, so a later unit sees earlier departures.
    // A failed placement instead occupies its slot until the end of the pass.
    fn disperse_stacks(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        let mut stranded = Vec::new();
        let mut cursor = 0;
        while let Some((slot, instance)) = self
            .state
            .players()
            .get(actor)
            .unwrap()
            .next_unit_instance(cursor)
        {
            cursor = slot + 1;
            let crate::state::UnitInstance::Unit(unit) = instance else {
                continue;
            };
            let s = &self.state;
            let Some(u) = s.units().get(unit) else {
                continue;
            };
            if !movement::orders::must_disperse(
                crate::World::from_parts(&self.rules, s, &self.runtime),
                u,
            ) {
                continue;
            }
            let from = u.plot;
            let Some(to) = movement::placement::alternate_for_member(
                &self.rules,
                s,
                u,
                from,
                &s.players().get(actor).unwrap().discovered,
                |_| false,
            ) else {
                stranded.push(unit);
                continue;
            };
            let formation = s.escort_group(unit);
            let origins = formation
                .members()
                .map(|id| (id, s.units().get(id).unwrap().plot))
                .collect::<Vec<_>>();
            movement::placement::place_valid_prefix(
                &mut self.state.world_with_rules(&self.rules, &mut self.runtime),
                unit,
                to,
            );

            for (unit, from) in origins {
                if from != to && self.state.units().get(unit).is_some_and(|u| u.plot == to) {
                    events.push(GameEvent::UnitMoved { unit, from, to });
                }
            }
        }
        let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);
        for unit in stranded {
            if w.state().units().get(unit).is_some() {
                // Commands::Start bypasses voluntary CanStart. Delete kills
                // the parent immediately, while its aircraft die delayed.
                crate::lifecycle::delete_unit(&mut w, unit);
                events.push(GameEvent::UnitDisbanded {
                    player: actor,
                    unit,
                });
            }
        }
    }
}
