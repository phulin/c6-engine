use crate::engine::dispatch::Dispatch;
use crate::engine::{CommandError, Simulator};
use crate::movement;
use crate::movement::search::MovementPolicy;
use crate::state::StandingOrder;
use c6_core::{PlayerId, PlotId, UnitId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MovementOrder {
    Escort {
        guard: UnitId,
        /// UnitId::NONE selects the only compatible formation on this layer.
        charge: UnitId,
    },
    BreakEscort {
        unit: UnitId,
    },
    SwapUnits {
        unit: UnitId,
        to: PlotId,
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
    pub(in crate::engine) fn movement(self, command: &MovementOrder) -> Result<(), CommandError> {
        let actor = self.actor;
        let sim = self.sim();
        let s = &sim.state;
        let step = match *command {
            MovementOrder::FinishMoves { unit } => {
                if !movement::orders::can_finish_moves(s, actor, unit) {
                    return Err("unit cannot finish tactical movement".into());
                }
                if let Some(w) = &mut self.world() {
                    // The tactical controller sets ProcessedTurn separately.
                    // FinishMoves still refreshes the whole formation's moved flag.
                    movement::finish_preserving_activity(w, unit);
                }
                return Ok(());
            }
            MovementOrder::DisperseStacks => {
                if !movement::orders::needs_dispersion(sim.state(), actor) {
                    return Err("no AI stacking conflict".into());
                }
                if let Some(sim) = self.commit() {
                    sim.disperse_stacks(actor);
                }
                return Ok(());
            }
            MovementOrder::Escort { guard, charge } => {
                let implicit = charge.is_none();
                let charge = movement::escort_target(s, actor, guard, charge)
                    .ok_or(movement::MoveError::InvalidEscort)?;
                let (first, second) = if implicit {
                    (charge, guard)
                } else {
                    (guard, charge)
                };
                if let Some(mut w) = self.world() {
                    movement::change_escort(&mut w, first, Some(second));
                }
                return Ok(());
            }
            MovementOrder::BreakEscort { unit } => {
                if !s
                    .units()
                    .get(unit)
                    .is_some_and(|u| u.owner == actor && u.escort.is_some())
                {
                    return Err(movement::MoveError::InvalidEscort.into());
                }
                if let Some(w) = &mut self.world() {
                    movement::change_escort(w, unit, None);

                    // ExitFormation::Start places the new solo formation at
                    // its current position. Merely unlinking (e.g. on death)
                    // does not do this. A completed fortify stays on sentry
                    // even when placement removes its defense bonus.
                    let u = w.state().units().get(unit).unwrap();
                    let plot = u.plot;
                    if u.standing_order == StandingOrder::Fortify && !u.has_pending_operation() {
                        w.set_unit_standing_order(unit, StandingOrder::Sentry);
                    }
                    w.move_formation(unit, plot);
                    movement::placement::finish_placement(w, unit);
                }
                return Ok(());
            }
            MovementOrder::SwapUnits { unit: first, to } => {
                let (second, steps) = movement::prepare_swap_order(sim.state(), actor, first, to)?;
                if let Some(w) = &mut self.world() {
                    for (unit, step) in [first, second].into_iter().zip(steps) {
                        // SwapUnits::Start wakes and clears both formations,
                        // including ships that detach during the exchange.
                        for member in w.state().escort_group(unit).members() {
                            movement::orders::clear(w, member, true);
                        }
                        let Some(step) = step else { continue };
                        movement::apply_step(w, step);
                    }
                }
                return Ok(());
            }
            MovementOrder::TransferToCity { unit, to } => {
                movement::transfer::validate(sim.state(), actor, unit, to)?;
                if let Some(w) = &mut self.world() {
                    movement::change_escort(w, unit, None);
                    movement::transfer::place(w, unit, to);
                }
                return Ok(());
            }
            MovementOrder::MoveToUnit { unit, target }
            | MovementOrder::WaitFor { unit, target } => {
                let waiting = matches!(command, MovementOrder::WaitFor { .. });
                if !movement::orders::can_target_unit(s, actor, unit, target, waiting) {
                    return Err("invalid unit operation target".into());
                }
                let order = if !s.units().get(unit).unwrap().movement.is_zero() {
                    StandingOrder::None
                } else if waiting {
                    StandingOrder::HeldWaitFor { target: target }
                } else {
                    StandingOrder::HeldMoveToUnit { target: target }
                };
                if let Some(w) = &mut self.world() {
                    w.set_unit_standing_order(unit, order);
                }
                return Ok(());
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
                if !movement::orders::can_move_to(s, actor, unit, destination) {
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
                if let Some(sim) = self.commit() {
                    let mut world = sim.world_mut();
                    world.set_unit_avoid_capture(
                        unit,
                        projection.is_some_and(MovementPolicy::avoids_capture),
                    );
                    world.set_unit_standing_order(
                        unit,
                        if world.unit(unit).movement.is_zero() {
                            StandingOrder::HeldMoveTo {
                                destination,
                                allow_attack,
                            }
                        } else {
                            StandingOrder::MoveTo {
                                destination,
                                allow_attack,
                            }
                        },
                    );
                    world.set_waypoints(unit, steps);
                    sim.advance_unit_move_to(actor, unit, false, projection);
                }
                return Ok(());
            }
            MovementOrder::Cancel { unit } => {
                if !movement::orders::can_cancel(s, actor, unit) {
                    return Err("no cancellable operation".into());
                }
                if let Some(w) = &mut self.world() {
                    movement::orders::clear(w, unit, false);
                }
                return Ok(());
            }
            MovementOrder::Wake { unit } => {
                if !movement::orders::can_wake(s, actor, unit) {
                    return Err("unit is not waiting".into());
                }
                if let Some(w) = &mut self.world() {
                    movement::orders::clear(w, unit, true);
                }
                return Ok(());
            }
            MovementOrder::AutomateExplore { unit } => {
                if !movement::exploration::can_automate_explore(sim.state(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                if let Some(sim) = self.commit() {
                    let order = if sim.state().units().get(unit).unwrap().movement.is_zero() {
                        StandingOrder::HeldExplore
                    } else {
                        StandingOrder::AutomateExploration
                    };
                    sim.world_mut().set_unit_standing_order(unit, order);
                    sim.advance_exploration(actor, unit);
                }
                return Ok(());
            }
            MovementOrder::Alert { unit } => {
                if !movement::orders::can_alert(sim.state(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                if let Some(w) = &mut self.world() {
                    w.set_unit_alert(unit);
                }
                return Ok(());
            }
            MovementOrder::FortifyUnit { unit } => {
                if !movement::orders::can_fortify(sim.state(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                if let Some(w) = &mut self.world() {
                    movement::orders::fortify(w, unit, false);
                }
                return Ok(());
            }
            MovementOrder::SkipUnit { unit } => {
                if !movement::orders::can_skip(sim.state(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                if let Some(w) = &mut self.world() {
                    w.set_unit_standing_order(unit, StandingOrder::Skip);
                    // Waiting preserves whether this unit already acted.
                }
                return Ok(());
            }
            MovementOrder::Sleep { unit } => {
                if !movement::orders::can_sleep(sim.state(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                if let Some(w) = &mut self.world() {
                    w.set_unit_standing_order(unit, StandingOrder::Sleep);
                }
                return Ok(());
            }
            MovementOrder::RestRepair { unit } => {
                if !movement::orders::can_rest_repair(sim.state(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                if let Some(w) = &mut self.world() {
                    w.rest_repair_unit(unit);
                }
                return Ok(());
            }
            MovementOrder::FortifyUntilHealed { unit } => {
                if !movement::orders::can_heal(sim.state(), actor, unit) {
                    return Err("unit cannot take this order".into());
                }
                if let Some(w) = &mut self.world() {
                    movement::orders::fortify(w, unit, true);
                }
                return Ok(());
            }
            MovementOrder::MoveUnit { unit, to } => {
                movement::prepare_step(sim.state(), actor, unit, to)?
            }
            MovementOrder::CrossTunnel { unit, to } => {
                movement::infrastructure::crossing(sim.state(), actor, unit, to)?
            }
            MovementOrder::Airlift { unit, to } | MovementOrder::Paradrop { unit, to } => {
                let lift = matches!(command, MovementOrder::Airlift { .. });
                let kind = if lift {
                    movement::airlift::Flight::Airlift
                } else {
                    movement::airlift::Flight::Paradrop
                };
                kind.prepare(sim.state(), actor, unit, to)?
            }
            MovementOrder::Jump { unit, to } => {
                movement::prepare_jump(sim.state(), actor, unit, to)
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
        if let Some(sim) = self.commit() {
            let mut world = sim.world_mut();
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
                world.set_unit_standing_order(step.unit, StandingOrder::None);
            }
            movement::resolve_step(&mut world, step, !flight);
            if ordinary {
                sim.advance_teleports(step.unit);
            }
        }
        Ok(())
    }
}

impl Simulator {
    // Placement is immediate, so a later unit sees earlier departures.
    // A failed placement instead occupies its slot until the end of the pass.
    pub(in crate::engine) fn disperse_stacks(&mut self, actor: PlayerId) {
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
            if !movement::orders::must_disperse(self.state(), u) {
                continue;
            }
            let from = u.plot;
            let Some(to) = movement::placement::alternate_for_member(
                s,
                u,
                from,
                &s.players().get(actor).unwrap().discovered,
                |_| false,
            ) else {
                stranded.push(unit);
                continue;
            };
            movement::placement::place_valid_prefix(&mut self.world_mut(), unit, to);
        }
        let mut w = self.world_mut();
        for unit in stranded {
            if w.state().units().get(unit).is_some() {
                // Commands::Start bypasses voluntary CanStart. Delete kills
                // the parent immediately, while its aircraft die delayed.
                crate::lifecycle::delete_unit(&mut w, unit);
            }
        }
    }
}
