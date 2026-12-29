use crate::engine::orders::RouteOrder;
use crate::engine::{CommandError, GameEvent, Simulator};
use crate::movement;
use c6_core::{PlayerId, PlotId, UnitId};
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
        /// XP2 0x9001 also requires known terrain and avoids threatened water.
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

pub(in crate::engine) enum Plan {
    DisperseStacks,
    FinishMoves(UnitId),
    Jump(crate::movement::StepPlan),
    Flight(movement::StepPlan, movement::airlift::Flight),
    Escort(UnitId, Option<UnitId>),
    Swap(movement::SwapPlan),
    Move(movement::StepPlan),
    UnitTarget(UnitId, StandingOrder),
    Transfer(movement::transfer::Transfer),
    MoveTo {
        unit: UnitId,
        destination: PlotId,
        steps: Vec<c6_state::game::Waypoint>,
        projection: Option<RouteOrder>,
        allow_attack: bool,
    },
    Fortify(UnitId),
    Skip(UnitId),
    Cancel(UnitId),
    Wake(UnitId),
    Sleep(UnitId),
    Heal(UnitId),
    RestRepair(UnitId),
    Alert(UnitId),
    AutomateExplore(UnitId),
}

impl Plan {
    pub(in crate::engine) fn can_sync_spatial(&self) -> bool {
        matches!(
            self,
            Self::FinishMoves(_)
                | Self::Transfer(_)
                | Self::Jump(_)
                | Self::Flight(..)
                | Self::UnitTarget(..)
                | Self::Move(_)
                | Self::MoveTo { .. }
                | Self::Sleep(_)
                | Self::Heal(_)
                | Self::RestRepair(_)
                | Self::AutomateExplore(_)
                | Self::Alert(_)
                | Self::Cancel(_)
                | Self::Wake(_)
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
        type Test = fn(
            &c6_rules::CompiledRules,
            &c6_state::GameState,
            &crate::SimRuntime,
            PlayerId,
            UnitId,
        ) -> bool;
        let rest = |unit, check: Test, plan: Plan| {
            check(&self.rules, &self.state, &self.runtime, actor, unit)
                .then_some(plan)
                .ok_or_else(|| CommandError::Rule("unit cannot take this order".into()))
        };
        match command {
            MovementOrder::FinishMoves { unit } => {
                movement::orders::can_finish_moves(&self.rules, &self.state, actor, *unit)
                    .then_some(Plan::FinishMoves(*unit))
                    .ok_or_else(|| {
                        CommandError::Rule("unit cannot finish tactical movement".into())
                    })
            }
            MovementOrder::DisperseStacks => {
                movement::orders::needs_dispersion(&self.rules, &self.state, &self.runtime, actor)
                    .then_some(Plan::DisperseStacks)
                    .ok_or_else(|| CommandError::Rule("no AI stacking conflict".into()))
            }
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
            MovementOrder::SwapUnits { first, second } => {
                Ok(Plan::Swap(movement::prepare_swap_order(
                    &self.rules,
                    &self.state,
                    &self.runtime,
                    actor,
                    *first,
                    *second,
                )?))
            }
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
            MovementOrder::MoveToUnit { unit, target }
            | MovementOrder::WaitFor { unit, target } => {
                let waiting = matches!(command, MovementOrder::WaitFor { .. });
                if !movement::orders::can_target_unit(
                    &self.rules,
                    &self.state,
                    actor,
                    *unit,
                    *target,
                    waiting,
                ) {
                    return Err(CommandError::Rule("invalid unit operation target".into()));
                }
                let order = if !self.state.units().get(*unit).unwrap().movement.is_zero() {
                    StandingOrder::None
                } else if waiting {
                    StandingOrder::HeldWaitFor { target: *target }
                } else {
                    StandingOrder::HeldMoveToUnit { target: *target }
                };
                Ok(Plan::UnitTarget(*unit, order))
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
                if !movement::orders::can_move_to(
                    &self.rules,
                    &self.state,
                    actor,
                    *unit,
                    *destination,
                ) {
                    return Err(CommandError::Rule(
                        "unit cannot queue this destination".into(),
                    ));
                }
                let mut steps = Vec::new();
                if let MovementOrder::MoveVia { via, .. } = command {
                    let g = self.state.board().geometry();
                    if via.len() >= g.plot_count() {
                        return Err(CommandError::Rule("route too long".into()));
                    }
                    let u = self.state.units().get(*unit).unwrap();
                    let mut from = self.state.formation_plot(u);
                    let visible = &self.state.players().get(actor).unwrap().visible;
                    let mut boundary = false;
                    for &plot in via.iter().chain(std::iter::once(destination)) {
                        if plot.index() >= g.plot_count() || plot == from {
                            return Err(CommandError::Rule("invalid waypoint".into()));
                        }
                        let hidden = !visible.contains(plot.index());
                        steps.push(c6_state::game::Waypoint {
                            unseen: hidden && (!boundary || plot == *destination),
                            plot,
                            turn: self.state.turn(),
                            tunnel: !g.is_adjacent(from, plot),
                        });
                        boundary |= hidden;
                        from = plot;
                    }
                    steps.reverse();
                }
                Ok(Plan::MoveTo {
                    projection: match command {
                        MovementOrder::ExploreTo {
                            ignore_future_blockers,
                            ..
                        } => Some(RouteOrder::ExploreTo(*ignore_future_blockers)),
                        MovementOrder::ProjectedMove {
                            known_only: true,
                            avoid_land_danger,
                            ..
                        } => Some(RouteOrder::KnownProjected(*avoid_land_danger)),
                        // The capture restriction (0x8) applies independently
                        // of the known-terrain flag (0x1). Standard seed 43,
                        // event 22590, routes a builder with flags 0x100a.
                        MovementOrder::ProjectedMove {
                            avoid_land_danger, ..
                        } => Some(RouteOrder::Projected(*avoid_land_danger)),
                        _ => None,
                    },
                    allow_attack: matches!(command, MovementOrder::AttackMove { .. })
                        && self
                            .state
                            .players()
                            .get(actor)
                            .unwrap()
                            .visible
                            .contains(destination.index()),
                    steps,
                    unit: *unit,
                    destination: *destination,
                })
            }
            MovementOrder::Cancel { unit } => {
                if !movement::orders::can_cancel(&self.state, actor, *unit) {
                    return Err(CommandError::Rule("no cancellable operation".into()));
                }
                Ok(Plan::Cancel(*unit))
            }
            MovementOrder::Wake { unit } => {
                if !movement::orders::can_wake(&self.state, actor, *unit) {
                    return Err(CommandError::Rule("unit is not waiting".into()));
                }
                Ok(Plan::Wake(*unit))
            }
            MovementOrder::AutomateExplore { unit } => rest(
                *unit,
                movement::exploration::can_automate_explore,
                Plan::AutomateExplore(*unit),
            ),
            MovementOrder::Alert { unit } => {
                rest(*unit, movement::orders::can_alert, Plan::Alert(*unit))
            }
            MovementOrder::FortifyUnit { unit } => {
                rest(*unit, movement::orders::can_fortify, Plan::Fortify(*unit))
            }
            MovementOrder::SkipUnit { unit } => {
                rest(*unit, movement::orders::can_skip, Plan::Skip(*unit))
            }
            MovementOrder::Sleep { unit } => {
                rest(*unit, movement::orders::can_sleep, Plan::Sleep(*unit))
            }
            MovementOrder::RestRepair { unit } => rest(
                *unit,
                movement::orders::can_rest_repair,
                Plan::RestRepair(*unit),
            ),
            MovementOrder::FortifyUntilHealed { unit } => {
                rest(*unit, movement::orders::can_heal, Plan::Heal(*unit))
            }
            MovementOrder::Airlift { unit, to } | MovementOrder::Paradrop { unit, to } => {
                let lift = matches!(command, MovementOrder::Airlift { .. });
                let kind = if lift {
                    movement::airlift::Flight::Airlift
                } else {
                    movement::airlift::Flight::Paradrop
                };
                let step = kind
                    .prepare(&self.rules, &self.state, &self.runtime, actor, *unit, *to)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                // A drop, like Jump, detaches just its issuer.
                Ok(Plan::Flight(step, kind))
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
            Plan::DisperseStacks => self.disperse_stacks(actor, events),
            Plan::FinishMoves(unit) => {
                // The tactical controller sets ProcessedTurn separately.
                // FinishMoves still refreshes the whole formation's moved flag.
                movement::finish_preserving_activity(
                    &mut self.state.world_mut(&mut self.deltas),
                    unit,
                );
            }
            Plan::Escort(id, other) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                movement::change_escort(&self.rules, &mut world, id, other);
                if other.is_none() {
                    // ExitFormation::Start places the new solo formation at
                    // its current position. Merely unlinking (e.g. on death)
                    // does not do this. A completed fortify stays on sentry
                    // even when placement removes its defense bonus.
                    let u = world.state().units().get(id).unwrap();
                    let plot = u.plot;
                    if u.standing_order == StandingOrder::Fortify && !u.has_pending_operation() {
                        world.edit_unit(id, |u| u.standing_order = StandingOrder::Sentry);
                    }
                    world.move_formation(id, plot);
                    movement::placement::finish_placement(&self.rules, &mut world, id);
                }
            }
            Plan::Swap(movement::SwapPlan {
                steps,
                blocked_return,
            }) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                for step in steps {
                    // SwapUnits::Start wakes and clears both formations,
                    // including ships that detach during the exchange.
                    for member in world.state().escort_group(step.unit).members() {
                        movement::orders::clear(&mut world, member, true);
                    }
                    if blocked_return && step.unit == steps[1].unit {
                        continue;
                    }
                    let result = movement::apply_step(&self.rules, &mut world, &self.runtime, step);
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
            }
            Plan::Transfer(plan) => {
                plan.apply(&self.rules, &mut self.state.world_mut(&mut self.deltas));
                events.push(GameEvent::UnitMoved {
                    unit: plan.unit,
                    from: plan.from,
                    to: plan.to,
                });
            }
            Plan::Move(step) | Plan::Jump(step) | Plan::Flight(step, _) => {
                let outcome = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    if matches!(
                        plan,
                        Plan::Jump(_) | Plan::Flight(_, movement::airlift::Flight::Paradrop)
                    ) {
                        movement::change_escort(&self.rules, &mut world, step.unit, None);
                    }
                    if matches!(plan, Plan::Move(_)) {
                        for id in world.state().escort_group(step.unit).members() {
                            movement::orders::clear(&mut world, id, true);
                        }
                    } else {
                        world.edit_unit(step.unit, |u| u.standing_order = StandingOrder::None);
                    }
                    movement::resolve_step(
                        &self.rules,
                        &mut world,
                        &self.runtime,
                        step,
                        !matches!(plan, Plan::Flight(..)),
                    )
                };
                if matches!(plan, Plan::Move(_)) {
                    self.resolve_arrivals();
                    self.advance_teleports(step.unit);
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
            }
            Plan::UnitTarget(unit, order) => {
                self.state
                    .world_mut(&mut self.deltas)
                    .edit_unit(unit, |u| u.standing_order = order);
            }
            Plan::MoveTo {
                projection,
                allow_attack,
                unit,
                destination,
                steps,
            } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    world.edit_unit(unit, |u| {
                        u.avoid_capture = projection.is_some_and(RouteOrder::avoids_capture);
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
                }
                self.advance_unit_move_to(actor, unit, false, projection, events);
            }
            Plan::Wake(unit) | Plan::Cancel(unit) => {
                movement::orders::clear(
                    &mut self.state.world_mut(&mut self.deltas),
                    unit,
                    matches!(plan, Plan::Wake(_)),
                );
            }
            Plan::Sleep(unit) => {
                self.state
                    .world_mut(&mut self.deltas)
                    .edit_unit(unit, |u| u.standing_order = StandingOrder::Sleep);
            }
            Plan::RestRepair(unit) => {
                self.state
                    .world_mut(&mut self.deltas)
                    .edit_unit(unit, movement::orders::rest_repair);
            }
            Plan::Heal(unit) => {
                movement::orders::fortify(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    unit,
                    true,
                );
            }
            Plan::AutomateExplore(unit) => {
                self.state.world_mut(&mut self.deltas).edit_unit(unit, |u| {
                    u.standing_order = if u.movement.is_zero() {
                        StandingOrder::HeldExplore
                    } else {
                        StandingOrder::AutomateExploration
                    };
                });
                self.advance_exploration(actor, unit, events);
            }
            Plan::Alert(unit) => {
                self.state
                    .world_mut(&mut self.deltas)
                    .edit_unit(unit, |u| movement::orders::alert(&self.rules, u));
            }
            Plan::Fortify(unit) => {
                movement::orders::fortify(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    unit,
                    false,
                );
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
            let c6_state::UnitInstance::Unit(unit) = instance else {
                continue;
            };
            let s = &self.state;
            let Some(u) = s.units().get(unit) else {
                continue;
            };
            if !movement::orders::must_disperse(&self.rules, s, &self.runtime, u) {
                continue;
            }
            let from = u.plot;
            let Some(to) = movement::placement::alternate_for_member(
                &self.rules,
                s,
                u,
                from,
                &crate::visibility::units::placement_discoveries(
                    &self.rules,
                    s,
                    &self.deltas,
                    actor,
                ),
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
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                unit,
                to,
            );
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
            self.publish_sight();
            for (unit, from) in origins {
                if from != to && self.state.units().get(unit).is_some_and(|u| u.plot == to) {
                    events.push(GameEvent::UnitMoved { unit, from, to });
                }
            }
        }
        let mut w = self.state.world_mut(&mut self.deltas);
        for unit in stranded {
            if w.state().units().get(unit).is_some() {
                // Commands::Start bypasses voluntary CanStart. Delete kills
                // the parent immediately, while its aircraft die delayed.
                crate::lifecycle::delete_unit(&self.rules, &mut w, unit);
                events.push(GameEvent::UnitDisbanded {
                    player: actor,
                    unit,
                });
            }
        }
    }
}
