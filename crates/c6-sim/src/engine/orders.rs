//! Persistent movement orders. Only the chosen waypoints survive a checkpoint.
//! Validate one legal stop at a time, including every intervening friendly stack.
use super::{GameEvent, Simulator};
use crate::movement::{self, MoveError, StepPlan};
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::AttackMode;
use c6_state::{StandingOrder, Unit, game::Waypoint};

#[derive(Clone, Copy, PartialEq, Eq)]
enum RouteOrder {
    Move,
    Attack,
    Explore,
}

impl Simulator {
    fn prepare_segment(&self, unit: Unit, steps: &[Waypoint], segment: &mut Vec<StepPlan>) -> bool {
        segment.clear();
        let Ok(mut cursor) = movement::Cursor::new(&self.rules, &self.state, unit) else {
            return false;
        };
        for &waypoint in steps.iter().rev() {
            if waypoint.turn > self.state.turn()
                || waypoint.plot.index() >= self.state.board().plot_count()
            {
                return false;
            }
            let to = waypoint.plot;
            if !waypoint.tunnel && cursor.select(&self.rules, &self.state, to).is_err() {
                return false;
            }
            let prepare = |pass| {
                movement::prepare_from(
                    &self.rules,
                    &self.state,
                    &self.runtime,
                    &cursor,
                    to,
                    pass,
                    waypoint.tunnel,
                )
            };
            match prepare(false) {
                Ok(plan) => {
                    segment.push(plan);
                    return true;
                }
                Err(MoveError::BlockedByFriendlyStack) => {
                    let Ok(plan) = prepare(true) else {
                        return false;
                    };
                    if plan.triggers_zoc || plan.cost >= cursor.current.movement {
                        return false;
                    }
                    cursor.transit(&self.rules, &self.state, plan);
                    segment.push(plan);
                }
                Err(_) => return false,
            }
        }
        false
    }

    fn visible_enemies(&self, actor: PlayerId) -> impl Iterator<Item = UnitId> + '_ {
        let observer = self.state.players().get(actor).unwrap();
        self.runtime
            .visible_units(&observer.visible)
            .filter(move |&id| {
                self.state.units().get(id).is_some_and(|u| {
                    self.state.is_at_war(actor, u.owner)
                        && crate::visibility::sees_unit(&self.rules, &self.state, observer, u)
                })
            })
    }

    pub(super) fn advance_unit_move_to(
        &mut self,
        actor: PlayerId,
        unit: UnitId,
        resumed: bool,
        events: &mut Vec<GameEvent>,
    ) {
        let Some(u) = self.state.units().get(unit) else {
            return;
        };
        let StandingOrder::MoveTo {
            destination,
            allow_attack,
        } = u.standing_order
        else {
            return;
        };
        if u.owner != actor {
            return;
        }
        let u = *u;
        let mut w = self.state.world_mut(&mut self.deltas);
        if !resumed && !u.movement.is_zero() {
            // On its initial update MoveTo clears every other member's
            // queue and wakes them, even if this request finds no path.
            for other in w.state().escort_group(unit).others(unit) {
                movement::orders::clear(&mut w, other, true);
            }
        }
        self.runtime.sync_spatial(&self.state, &mut self.deltas);
        let order = if allow_attack {
            let visible = self
                .state
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(destination.index());
            if resumed && visible && self.move_attack_target(&u, destination) {
                // Processing automatic moves cannot initiate combat.
                movement::orders::clear(&mut self.state.world_mut(&mut self.deltas), unit, true);
                return;
            }
            if visible {
                RouteOrder::Attack
            } else {
                RouteOrder::Move
            }
        } else {
            RouteOrder::Move
        };
        self.follow_route(actor, unit, destination, order, events);
    }

    fn attack_mode(&self, u: &Unit) -> AttackMode {
        if self.rules.unit(u.kind).religious_strength > 0 {
            AttackMode::Theological
        } else {
            AttackMode::Melee
        }
    }

    fn move_attack_target(&self, u: &Unit, goal: PlotId) -> bool {
        let mode = self.attack_mode(u);
        crate::combat::check_attack_readiness(&self.rules, &self.state, u, mode).is_ok()
            && crate::combat::resolve_target_on_plot(
                &self.rules,
                &self.state,
                &self.runtime,
                u.owner,
                mode,
                goal,
            )
            .is_some()
    }

    pub(super) fn advance_exploration(
        &mut self,
        actor: PlayerId,
        unit: UnitId,
        events: &mut Vec<GameEvent>,
    ) {
        self.runtime.sync_spatial(&self.state, &mut self.deltas);
        self.publish_sight();
        self.runtime.sync_spatial(&self.state, &mut self.deltas);
        let mut forbidden = Vec::new();
        loop {
            let Some(u) = self.state.units().get(unit) else {
                return;
            };
            if u.owner != actor
                || u.moved_into_zoc
                || u.movement.is_zero()
                || u.standing_order != StandingOrder::AutomateExploration
            {
                return;
            }
            let from = u.plot;
            let Some(target) = movement::exploration::destination(
                &self.rules,
                &self.state,
                &self.runtime,
                u,
                &forbidden,
            ) else {
                // XP2 completes only if no target was attempted. After
                // progress, danger or promotion pauses the operation with
                // movement left. Exhausting local choices spends the rest.
                let done = forbidden.is_empty();
                let paused = u.can_promote()
                    || u.escort.is_some()
                    || movement::SpatialQueries::new(
                        &self.rules,
                        &self.state,
                        &self.runtime,
                        actor,
                    )
                    .take_observed_influence()[from.index()]
                        > 0;
                self.state.world_mut(&mut self.deltas).edit_unit(unit, |u| {
                    if done {
                        u.standing_order = StandingOrder::None;
                    } else if !paused {
                        u.movement = MovementPoints::ZERO;
                    }
                });
                return;
            };
            forbidden.push(from);
            self.follow_route(actor, unit, target, RouteOrder::Explore, events);
            if self.state.units().get(unit).is_some_and(|u| u.plot == from) {
                self.state
                    .world_mut(&mut self.deltas)
                    .edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
                return;
            }
        }
    }

    fn follow_route(
        &mut self,
        actor: PlayerId,
        unit: UnitId,
        destination: PlotId,
        order: RouteOrder,
        events: &mut Vec<GameEvent>,
    ) {
        let exploring = order == RouteOrder::Explore;
        let attacking = order == RouteOrder::Attack;
        let mut unit = unit;
        self.runtime.sync_spatial(&self.state, &mut self.deltas);
        let mut steps = {
            let mut world = self.state.world_mut(&mut self.deltas);
            world.invalidate_waypoints();
            world.take_waypoints(unit)
        };
        if steps.first().is_some_and(|p| p.plot != destination) {
            steps.clear();
        }
        let mut segment = std::mem::take(&mut self.runtime.scratch.segment);
        let mut spotted = std::mem::take(&mut self.runtime.scratch.spotted);
        let mut retry = false;
        let mut complete = false;
        loop {
            let Some(&cursor) = self.state.units().get(unit) else {
                break;
            };
            if self.state.formation_plot(&cursor) == destination {
                complete = true;
                break;
            }
            // The operation tests its final attack before HasMovedIntoZOC.
            if attacking
                && cursor.moved_into_zoc
                && !cursor.movement.is_zero()
                && self
                    .state
                    .board()
                    .geometry()
                    .is_adjacent(cursor.plot, destination)
                && let Ok(plan) = self.prepare_combat(
                    actor,
                    &super::CombatOrder::Attack {
                        attacker: unit,
                        plot: destination,
                        mode: self.attack_mode(&cursor),
                    },
                )
            {
                self.apply_combat(actor, plan, events);
                complete = true;
                break;
            }
            if movement::formation_cursor(&self.rules, &self.state, cursor)
                .map_or(true, |v| v.movement == MovementPoints::ZERO)
            {
                break;
            }
            // UpdatePathCache first retries a newly visible destination.
            // At the old visibility boundary try this turn's stop, then
            // fall back to the original goal if that stop became illegal.
            let visible = &self.state.players().get(actor).unwrap().visible;
            if steps
                .first()
                .is_some_and(|p| p.unseen && visible.contains(p.plot.index()))
            {
                steps.clear();
            } else if steps
                .last()
                .is_some_and(|p| p.unseen && p.turn <= self.state.turn())
            {
                let stop = steps
                    .iter()
                    .find(|p| p.turn <= self.state.turn())
                    .unwrap()
                    .plot;
                steps.clear();
                if stop != destination && !exploring && !attacking {
                    let view = movement::exploration_view(&self.rules, &self.state, &cursor);
                    if let Some(path) = movement::route(
                        &self.rules,
                        &self.state,
                        &mut self.runtime,
                        unit,
                        stop,
                        view,
                        usize::MAX,
                    ) {
                        cache_route(&mut steps, path, self.state.turn(), visible);
                    }
                }
            }
            if steps.is_empty() {
                // A rejected live step may reveal a nearby obstacle. Refresh
                // this observer before replanning, without exposing a distant
                // hidden blocker through the route or the order's success.
                if retry {
                    crate::visibility::refresh_player_mask(
                        &self.rules,
                        &mut self.state.world_mut(&mut self.deltas),
                        &mut self.runtime,
                        c6_core::BitMask64::bit(actor.index()),
                    );
                    self.runtime.sync_spatial(&self.state, &mut self.deltas);
                }
                let turn = self.state.turn();
                let mut query;
                let path = if exploring || attacking {
                    query = movement::SpatialQueries::new(
                        &self.rules,
                        &self.state,
                        &self.runtime,
                        actor,
                    );
                    if attacking {
                        query.attack_route(unit, destination)
                    } else {
                        query.exploration_route(unit, destination, true, true)
                    }
                } else {
                    let view = movement::exploration_view(&self.rules, &self.state, &cursor);
                    movement::route(
                        &self.rules,
                        &self.state,
                        &mut self.runtime,
                        unit,
                        destination,
                        view,
                        usize::MAX,
                    )
                };
                let Some(path) = path.filter(|p| !p.is_empty()) else {
                    complete = true;
                    break;
                };
                cache_route(
                    &mut steps,
                    path,
                    turn,
                    &self.state.players().get(actor).unwrap().visible,
                );
            }
            if steps.last().is_some_and(|p| p.turn > self.state.turn()) {
                break;
            }
            if attacking
                && steps
                    .last()
                    .is_some_and(|p| p.plot == destination && !p.tunnel)
            {
                let attack = super::CombatOrder::Attack {
                    attacker: unit,
                    plot: destination,
                    mode: self.attack_mode(&cursor),
                };
                if let Ok(plan) = self.prepare_combat(actor, &attack) {
                    self.apply_combat(actor, plan, events);
                    complete = true;
                    break;
                }
            }
            if !self.prepare_segment(cursor, &steps, &mut segment) {
                // A changed occupant, ZoC or previously unseen obstacle can
                // invalidate the next leg. Retry once from the last legal stop.
                if retry {
                    complete = true;
                    break;
                }
                retry = true;
                steps.clear();
                continue;
            }
            retry = false;
            let mut interrupted = false;
            let mut landed = false;
            for &step in &segment {
                steps.pop();
                landed |= step.parked;
                if step.unit != unit {
                    unit = step.unit;
                    self.state.world_mut(&mut self.deltas).edit_unit(unit, |u| {
                        u.standing_order = StandingOrder::MoveTo {
                            destination,
                            allow_attack: attacking,
                        }
                    });
                }
                if !exploring && !interrupted {
                    spotted.clear();
                    spotted.extend(self.visible_enemies(actor));
                }
                let outcome = movement::apply_step(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    &self.runtime,
                    step,
                );
                self.resolve_arrivals();
                self.runtime.sync_spatial(&self.state, &mut self.deltas);
                // Reveal every crossed footprint, including transit-only
                // friendly stacks. Never strand a formation on a stack.
                self.publish_contact_effects(events);
                interrupted = interrupted
                    || !exploring && self.visible_enemies(actor).any(|id| !spotted.contains(&id));
                events.push(GameEvent::UnitMoved {
                    unit,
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
                // A forced relocation (including Bermuda) clears the
                // operation. Never replay the remaining waypoints from
                // the exit or put them back on the cleared queue.
                if self.state.units().get(unit).is_none_or(|u| {
                    u.owner != actor || u.plot != step.to || !u.has_pending_operation()
                }) {
                    steps.clear();
                    interrupted = true;
                    break;
                }
            }
            // The naval route may have assumed water in unexplored territory.
            // Replan from the actual landing with the remaining members.
            if landed {
                steps.clear();
            }
            if interrupted {
                complete = true;
                break;
            }
        }
        self.runtime.scratch.spotted = spotted;
        self.runtime.scratch.segment = segment;
        let mut world = self.state.world_mut(&mut self.deltas);
        // Exploration goals are local to this update.
        if exploring
            || world
                .state()
                .units()
                .get(unit)
                .is_none_or(|u| u.owner != actor)
        {
            return;
        }
        if complete {
            world.edit_unit(unit, |u| u.standing_order = StandingOrder::None);
        } else if !steps.is_empty() {
            world.set_waypoints(unit, steps);
        }
    }
}

fn cache_route(
    steps: &mut Vec<Waypoint>,
    path: &[movement::Arrival],
    turn: u32,
    visible: &c6_core::BitSet,
) {
    let boundary = path.iter().position(|a| !visible.contains(a.plot.index()));
    steps.extend(path.iter().enumerate().rev().map(|(i, a)| Waypoint {
        plot: a.plot,
        turn: turn.saturating_add(a.turn),
        tunnel: a.tunnel,
        unseen: Some(i) == boundary || i + 1 == path.len() && !visible.contains(a.plot.index()),
    }));
}
