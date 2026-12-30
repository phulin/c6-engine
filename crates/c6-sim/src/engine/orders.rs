//! Persistent movement orders. Only the chosen waypoints survive a checkpoint.
//! Validate one legal stop at a time, including every intervening friendly stack.
use super::{GameEvent, Simulator};
use crate::movement::{self, MoveError, StepPlan};
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::AttackMode;
use c6_state::{StandingOrder, Unit, game::Waypoint};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RouteOrder {
    Move,
    Attack,
    Explore,
    Projected(bool),
    KnownProjected(bool),
    ExploreTo(bool),
}

impl RouteOrder {
    pub(super) fn avoids_capture(self) -> bool {
        matches!(self, Self::KnownProjected(true) | Self::Projected(true))
    }
}

enum SegmentEnd {
    Stop,
    Transit,
}

impl Simulator {
    fn prepare_segment(
        &self,
        unit: Unit,
        steps: &[Waypoint],
        segment: &mut Vec<StepPlan>,
    ) -> Option<SegmentEnd> {
        segment.clear();
        let Ok(mut cursor) = movement::Cursor::new(&self.rules, &self.state, unit) else {
            return None;
        };
        let observer = self.state.players().get(unit.owner).unwrap();
        for &waypoint in steps.iter().rev() {
            if waypoint.turn > self.state.turn()
                || waypoint.plot.index() >= self.state.board().plot_count()
            {
                return None;
            }
            // Standard 44, 278727. Crossing occupied plots can reveal
            // an obstruction at the planned stop. Execute the transit
            // steps first, then update the path with the new sight.
            if waypoint.unseen && !segment.is_empty() {
                return Some(SegmentEnd::Transit);
            }
            let to = waypoint.plot;
            // A supplied leg skips GeneratePath. Check its visible nodes
            // against the same restrictions, including civilians which
            // direct placement alone would otherwise capture.
            if let StandingOrder::MoveTo {
                destination,
                allow_attack,
            } = unit.standing_order
                && observer.visible.contains(to.index())
            {
                if observer.human_difficulty.is_none()
                    && self.state.board().feature(to).danger() != 0
                    && movement::search::off_target_axes(
                        self.state.board().geometry(),
                        to,
                        Some(destination),
                    )
                {
                    return None;
                }
                if (!allow_attack || to != destination)
                    && self.rules.unit(unit.kind).on_primary_layer()
                    && self.runtime.units_at(to).any(|id| {
                        self.state.units().get(id).is_some_and(|other| {
                            self.state.is_at_war(unit.owner, other.owner)
                                && self.rules.unit(other.kind).on_primary_layer()
                                && crate::visibility::sees_unit(
                                    &self.rules,
                                    &self.state,
                                    observer,
                                    other,
                                )
                        })
                    })
                {
                    return None;
                }
            }
            if !waypoint.tunnel && cursor.select(&self.rules, &self.state, to).is_err() {
                return None;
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
                    return Some(SegmentEnd::Stop);
                }
                Err(MoveError::BlockedByFriendlyStack) => {
                    let Ok(plan) = prepare(true) else {
                        return None;
                    };
                    if plan.triggers_zoc || plan.cost >= cursor.current.movement {
                        return None;
                    }
                    cursor.transit(&self.rules, &self.state, plan);
                    segment.push(plan);
                }
                Err(_) => return None,
            }
        }
        None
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
        projection: Option<RouteOrder>,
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
        if !u.movement.is_zero() {
            // Each update wakes the other members, even without a path.
            // Standard 71598 clears the guard's Fortify when the settler
            // retries a stalled move during closing automation.
            for other in w.state().escort_group(unit).others(unit) {
                movement::orders::clear(&mut w, other, true);
            }
        }
        self.runtime
            .sync_spatial(&self.rules, &self.state, &mut self.deltas);
        let projection =
            projection.or_else(|| u.avoid_capture.then_some(RouteOrder::KnownProjected(true)));
        let player = self.state.players().get(actor).unwrap();
        let visible = player.visible.contains(destination.index());
        let in_fog = player.discovered.contains(destination.index()) && !visible;
        // TestMoveTo rejects occupied goals before generating a path.
        // Tactical orders check discovered tiles in fog (Online 48363,
        // Standard 37069). Ordinary AI moves also check unexplored goals,
        // including attack orders downgraded because the target is out of
        // sight (Standard 43386, 144907).
        let tactical = matches!(
            projection,
            Some(RouteOrder::Projected(_) | RouteOrder::KnownProjected(_))
        );
        let ordinary =
            projection.is_none() && !allow_attack && player.human_difficulty.is_none() && !visible;
        // A foreign military unit only blocks orders on its own layer.
        // Standard 45, 222728 sends a missionary to an archer's tile.
        if (tactical || ordinary)
            && !u.movement.is_zero()
            && self.rules.unit(u.kind).on_primary_layer()
            && self.runtime.units_at(destination).any(|id| {
                self.state.units().get(id).is_some_and(|v| {
                    // A peaceful foreign warrior blocks a builder's
                    // destination too (Online 54260).
                    actor != v.owner
                        && self.rules.unit(v.kind).on_primary_layer()
                        && (self.state.is_at_war(actor, v.owner)
                            || movement::orders::friendly_slot(&self.rules, &self.state, &u, v))
                        && (matches!(projection, Some(RouteOrder::KnownProjected(_)))
                            || ordinary
                            || in_fog
                            || crate::visibility::sees_unit(&self.rules, &self.state, player, v))
                })
            })
        {
            movement::orders::clear(&mut self.state.world_mut(&mut self.deltas), unit, true);
            return;
        }
        let order = if let Some(projection) = projection {
            projection
        } else if allow_attack {
            if resumed && visible && self.move_attack_target(&u, destination) {
                // Closing automation cannot initiate combat. A route
                // waiting on costly terrain has no attack to cancel yet.
                // In Standard 169890 another scout invalidates the cached
                // path, so check the first step with the remaining moves.
                let mut query =
                    movement::SpatialQueries::new(&self.rules, &self.state, &self.runtime, actor);
                if query
                    .attack_leg(unit, destination)
                    .and_then(|path| path.first())
                    .is_some_and(|step| step.turn > 0)
                {
                    return;
                }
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
        self.runtime
            .sync_spatial(&self.rules, &self.state, &mut self.deltas);
        self.publish_sight();
        self.runtime
            .sync_spatial(&self.rules, &self.state, &mut self.deltas);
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
                if done {
                    self.state
                        .world_mut(&mut self.deltas)
                        .complete_operation(unit);
                    self.advance_teleports(unit);
                } else if !paused {
                    self.state
                        .world_mut(&mut self.deltas)
                        .edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
                }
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

    // UpdatePathCache uses the same movement modifiers for the first-turn
    // stop and the original destination. A stop can still be in fog.
    fn route_to(
        &mut self,
        cursor: &Unit,
        goal: PlotId,
        order: RouteOrder,
        steps: &mut Vec<Waypoint>,
    ) {
        let actor = cursor.owner;
        let visible = &self.state.players().get(actor).unwrap().visible;
        let mut query;
        let path = if order == RouteOrder::Move {
            movement::search::move_to(&self.rules, &self.state, &mut self.runtime, cursor, goal)
        } else {
            query = movement::SpatialQueries::new(&self.rules, &self.state, &self.runtime, actor);
            if order == RouteOrder::Attack {
                query.attack_leg(cursor.id, goal)
            } else if let RouteOrder::ExploreTo(ignore_future) = order {
                query.exploration_route(cursor.id, goal, false, ignore_future)
            } else if order == RouteOrder::KnownProjected(false) {
                // Standard 46, 248375. The galley's 0x1001 order can
                // enter threatened coastal water. Land units receive
                // 0x9001, which checks danger on embarked steps.
                let influence = (self.rules.unit(cursor.kind).domain == c6_rules::Domain::Land)
                    .then(|| query.take_observed_influence());
                query.known_route(cursor.id, goal, influence.as_deref().map(|v| (v, true)))
            } else if order.avoids_capture() {
                let calculated;
                #[cfg(feature = "native-replay")]
                let initial = self
                    .initial_danger
                    .as_ref()
                    .filter(|(p, _)| *p == actor)
                    .map(|(_, v)| v);
                #[cfg(not(feature = "native-replay"))]
                let initial: Option<&movement::CivilianDanger> = None;
                let risk = if let Some(initial) = initial {
                    initial
                } else {
                    calculated = query.civilian_danger();
                    &calculated
                };
                if order == RouteOrder::Projected(true) {
                    query.projected_safe_route(cursor.id, goal, risk)
                } else {
                    query.known_route(cursor.id, goal, Some((&risk.for_goal(goal), false)))
                }
            } else if order == RouteOrder::Projected(false) {
                query.projected_route(cursor.id, goal, None)
            } else {
                query.exploration_route(cursor.id, goal, true, true)
            }
        };
        if let Some(path) = path {
            cache_route(steps, path, self.state.turn(), visible);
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
        self.runtime
            .sync_spatial(&self.rules, &self.state, &mut self.deltas);
        let mut steps = {
            let mut world = self.state.world_mut(&mut self.deltas);
            world.invalidate_waypoints();
            world.take_waypoints(unit)
        };
        // Repricing a newly visible stop can replace a civilian's path
        // with just the leg to that stop. Retain tomorrow's leg during
        // closing automation (Standard 42, 349948). Replacing the order
        // or refreshing movement already invalidates its waypoints.
        let deferred_stop = order == RouteOrder::KnownProjected(true)
            && steps.last().is_some_and(|p| p.turn > self.state.turn());
        if !deferred_stop && steps.first().is_some_and(|p| p.plot != destination) {
            steps.clear();
        }
        // A tactical AI move can continue past newly sighted enemies.
        // A newly visible defender on the goal still blocks a normal move.
        let player = self.state.players().get(actor).unwrap();
        let halt_on_contact = !exploring && player.kind != c6_state::PlayerKind::Barbarian;
        let tactical = player.computer_difficulty().is_some()
            || player.kind == c6_state::PlayerKind::CityState;
        // During closing automation a voluntary stop before a friendly
        // stack can still leave a legal alternative this turn (Standard
        // seed 44, 117355). A visible foreign archer at peace blocks the
        // same stop (Standard 43, 181900). Even a civilian replans around
        // a visible foreign unit (Standard 44, 253163 and 253239).
        if matches!(order, RouteOrder::KnownProjected(_))
            && let Some(next) = steps.last()
            && next.turn > self.state.turn()
            && let Some(u) = self.state.units().get(unit)
            && self.runtime.units_at(next.plot).any(|other| {
                let Some(v) = self.state.units().get(other) else {
                    return false;
                };
                other != unit
                    && movement::orders::friendly_slot(&self.rules, &self.state, u, v)
                    && if actor == v.owner {
                        // Standard 45, 265315. A missionary blocked by another
                        // missionary detours on closing even if the new path
                        // does not pass through the occupied tile next turn.
                        !order.avoids_capture()
                            || self.rules.unit(u.kind).class == c6_rules::UnitClass::Religious
                    } else {
                        crate::visibility::sees_unit(&self.rules, &self.state, player, v)
                    }
            })
        {
            steps.clear();
        }
        // A civilian waits behind its own stack (Standard 46, 98345),
        // but can continue once it moves away (124152, then 124165).
        // Recheck the route with capture avoidance before spending the move.
        if order == RouteOrder::KnownProjected(true)
            && let Some(next) = steps.last()
            && next.turn > self.state.turn()
            && self
                .state
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(next.plot.index())
            && let Some(&cursor) = self.state.units().get(unit)
        {
            match movement::prepare_step(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                unit,
                next.plot,
            ) {
                Ok(_) => steps.clear(),
                Err(
                    reason @ (MoveError::BlockedByFriendlyStack | MoveError::InsufficientMovement),
                ) => {
                    // Standard 45, 194875. A prophet can use its last move to
                    // approach a builder from another side and still pass
                    // through its tile tomorrow. The same applies to a builder
                    // approaching rainforest (Standard 46, 185360). The prophet
                    // at 268365 skips the blocked step entirely to arrive two
                    // turns earlier. Compare full routes only, since the old
                    // path can be a leg to an intermediate stop.
                    let mut alternate = Vec::new();
                    self.route_to(&cursor, destination, order, &mut alternate);
                    let faster = alternate
                        .first()
                        .zip(steps.first())
                        .is_some_and(|(new, old)| old.plot == destination && new.turn < old.turn);
                    let rejoins = |step: &Waypoint| {
                        alternate
                            .iter()
                            .any(|p| p.plot == step.plot && p.turn <= step.turn)
                    };
                    // Standard 43, 246005. If rough terrain takes the whole
                    // next turn, a builder can bypass that stop by returning
                    // to its city and rejoining the following leg on time.
                    let bypass = reason == MoveError::InsufficientMovement
                        && steps
                            .iter()
                            .rev()
                            .nth(1)
                            .is_some_and(|after| after.turn > next.turn && rejoins(after));
                    if alternate
                        .last()
                        .is_some_and(|p| p.turn == self.state.turn())
                        && (faster || rejoins(next) || bypass)
                    {
                        steps = alternate;
                    }
                }
                Err(_) => {}
            }
        }
        let mut segment = std::mem::take(&mut self.runtime.scratch.segment);
        let mut spotted = std::mem::take(&mut self.runtime.scratch.spotted);
        let mut retry = false;
        let mut complete = false;
        let mut fallback = None;
        loop {
            let Some(&cursor) = self.state.units().get(unit) else {
                break;
            };
            if self.state.formation_plot(&cursor) == destination {
                complete = true;
                break;
            }
            // ContinueMission restarts only while the formation can
            // move. A control lock is separate from a spent escort.
            let locked = movement::formation_cursor(&self.rules, &self.state, cursor)
                .map_or(true, |v| v.movement.is_zero());
            if locked
                && !(attacking
                    && !cursor.movement.is_zero()
                    && self
                        .state
                        .board()
                        .geometry()
                        .is_adjacent(cursor.plot, destination))
            {
                // An escort with no moves delays departure, but the settler
                // still has to find a safe route. Standard 71555 queues a
                // path for tomorrow. At 74817 every exit is dangerous.
                if order.avoids_capture() && !cursor.movement.is_zero() && steps.is_empty() {
                    self.route_to(&cursor, destination, order, &mut steps);
                    complete = steps.is_empty();
                }
                break;
            }
            // UpdatePathCache first retries a newly visible destination.
            // At the old visibility boundary try this turn's stop, then
            // fall back to the original goal if that stop became illegal.
            let visible = &self.state.players().get(actor).unwrap().visible;
            // A newly visible step reachable this turn still uses the
            // planned stop first (Standard 42, 300831). Recheck the full
            // route on known terrain only for a future waypoint.
            if order == RouteOrder::Projected(true)
                && steps.last().is_some_and(|p| {
                    p.unseen && p.turn > self.state.turn() && visible.contains(p.plot.index())
                })
            {
                steps.clear();
                self.route_to(
                    &cursor,
                    destination,
                    RouteOrder::KnownProjected(true),
                    &mut steps,
                );
            } else if steps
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
                let stop_visible = visible.contains(stop.index());
                steps.clear();
                if stop != destination {
                    self.route_to(&cursor, stop, order, &mut steps);
                    // A newly visible stop gets the first attempt (Standard
                    // 19624). If a lake blocks it, retry the original goal
                    // on known terrain (Standard 13035).
                    // In transit the search would allow a wait on the
                    // stack. Replan below with live occupancy instead.
                    if steps.is_empty()
                        && order == RouteOrder::Projected(false)
                        && stop_visible
                        && fallback.is_none()
                    {
                        let mut query = movement::SpatialQueries::new(
                            &self.rules,
                            &self.state,
                            &self.runtime,
                            actor,
                        );
                        if let Some(path) = query.known_route(cursor.id, destination, None) {
                            cache_route(
                                &mut steps,
                                path,
                                self.state.turn(),
                                &self.state.players().get(actor).unwrap().visible,
                            );
                        }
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
                    self.runtime
                        .sync_spatial(&self.rules, &self.state, &mut self.deltas);
                }
                self.route_to(&cursor, destination, order, &mut steps);
                if steps.is_empty() {
                    complete = true;
                    break;
                }
            }
            if steps.last().is_some_and(|p| p.turn > self.state.turn()) {
                break;
            }
            if attacking
                && steps
                    .last()
                    .is_some_and(|p| p.plot == destination && !p.tunnel && !p.unseen)
            {
                // A ranged approach ends at the last legal stop, even
                // when control would normally hold the order open.
                let def = self.rules.unit(cursor.kind);
                if !def.supports_attack_mode(self.attack_mode(&cursor))
                    && def.supports_attack_mode(AttackMode::Ranged)
                    && crate::combat::resolve_target_on_plot(
                        &self.rules,
                        &self.state,
                        &self.runtime,
                        actor,
                        AttackMode::Ranged,
                        destination,
                    )
                    .is_some()
                {
                    complete = true;
                    break;
                }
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
            if locked {
                break;
            }
            let Some(end) = self.prepare_segment(cursor, &steps, &mut segment) else {
                // A changed occupant, ZoC or previously unseen obstacle can
                // invalidate the next leg. Retry once from the last legal stop.
                if retry {
                    complete = true;
                    break;
                }
                retry = true;
                steps.clear();
                continue;
            };
            retry = false;
            match end {
                SegmentEnd::Stop => fallback = None,
                SegmentEnd::Transit => {
                    fallback.get_or_insert(self.state.formation_plot(&cursor));
                }
            }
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
                if halt_on_contact && !interrupted {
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
                self.runtime
                    .sync_spatial(&self.rules, &self.state, &mut self.deltas);
                // Reveal every crossed footprint, including transit-only
                // friendly stacks. Never strand a formation on a stack.
                self.publish_contact_effects(events);
                interrupted = interrupted
                    || halt_on_contact
                        && self.visible_enemies(actor).any(|id| {
                            !spotted.contains(&id)
                                && (!tactical
                                    || self.state.units().get(id).is_some_and(|u| {
                                        // Standard 45, 277013. Revealing a hostile
                                        // archer on the goal does not obstruct a
                                        // missionary on the religious layer.
                                        u.plot == destination
                                            && self.rules.unit(u.kind).layer_mask()
                                                == self.rules.unit(cursor.kind).layer_mask()
                                    }))
                        });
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
                // Forced relocation can clear the operation. Never restore
                // a cleared route from its old waypoints.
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
            // A tactical step can reveal a detour around a stack or rough
            // terrain before tomorrow's first waypoint (Standard 45,
            // 163676 and 171667). Preserve waits planned in sight and those
            // inherited on resumption (45, 51094 and 44, 117191).
            if landed
                || order == RouteOrder::KnownProjected(false)
                    && steps.last().is_some_and(|next| {
                        next.unseen
                            && next.turn > self.state.turn()
                            && self
                                .state
                                .players()
                                .get(actor)
                                .unwrap()
                                .visible
                                .contains(next.plot.index())
                    })
            {
                steps.clear();
            }
            if interrupted {
                complete = true;
                break;
            }
        }
        // If neither the planned stop nor the original goal was reachable
        // from the stack, place the unit back at its last legal stop. The
        // movement spent and tiles revealed in transit are retained.
        if let Some(to) = fallback
            && let Some(u) = self.state.units().get(unit)
            && u.owner == actor
            && movement::orders::crowded(&self.rules, &self.state, &self.runtime, u)
        {
            let from = u.plot;
            movement::placement::relocate(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                unit,
                to,
            );
            self.resolve_arrivals();
            self.runtime
                .sync_spatial(&self.rules, &self.state, &mut self.deltas);
            self.publish_contact_effects(events);
            events.push(GameEvent::UnitMoved { unit, from, to });
            complete = true;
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
            if matches!(
                world.state().units().get(unit).unwrap().standing_order,
                StandingOrder::MoveTo { .. }
            ) {
                world.complete_operation(unit);
                self.advance_teleports(unit);
            }
        } else if !steps.is_empty() && order != RouteOrder::KnownProjected(false) {
            // A civilian's planned stop survives closing automation even on
            // known terrain (Standard 43, 116434). Recheck the next step
            // above if it becomes affordable when another unit moves.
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
