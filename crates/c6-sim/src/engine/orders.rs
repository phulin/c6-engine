//! Persistent movement orders. Only the chosen waypoints survive a checkpoint.
//! Validate one legal stop at a time, including every intervening friendly stack.

use crate::movement::{self, MoveError, StepPlan};
use crate::state::{MoveMode, Unit, UnitOrders, game::Waypoint};
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::AttackMode;

use movement::search::{Danger, MovementPolicy};

/// Temporary information for one activation. Only the waypoints are saved.
struct Route {
    actor: PlayerId,
    unit: UnitId,
    destination: PlotId,
    order: MovementPolicy<'static>,
    steps: Vec<Waypoint>,
    fallback: Option<PlotId>,
    retry: bool,
    reached_stop: bool,
    resumed: bool,
}
enum Transition {
    Replan,
    Advance(SegmentEnd),
    Wait,
    Complete,
    Interrupted,
}

enum SegmentEnd {
    Stop,
    Transit,
}

impl crate::WorldMut<'_> {
    // A route can trigger new searches and visibility changes as it advances.
    fn with_route_buffers<T>(
        &mut self,
        run: impl FnOnce(&mut Self, &mut crate::runtime::RouteBuffers) -> T,
    ) -> T {
        let mut buffers = std::mem::take(&mut self.runtime_mut().scratch.route);
        let result = run(self, &mut buffers);
        self.runtime_mut().scratch.route = buffers;
        result
    }

    fn prepare_segment(
        &self,
        unit: Unit,
        steps: &[Waypoint],
        segment: &mut Vec<StepPlan>,
    ) -> Transition {
        segment.clear();
        let Ok(mut cursor) = movement::Cursor::new(self.state(), unit) else {
            return Transition::Replan;
        };
        let observer = self.state().players().get(unit.owner).unwrap();
        let mut leg = steps.iter().rev();
        while let Some(&waypoint) = leg.next() {
            // MoveTo allows stacking on intermediate placements, even
            // when the next step waits for tomorrow (66, 1907943).
            if waypoint.turn > self.state().turn() && !segment.is_empty() {
                return Transition::Advance(SegmentEnd::Transit);
            }
            if waypoint.turn > self.state().turn()
                || waypoint.plot.index() >= self.state().board().plot_count()
            {
                return Transition::Replan;
            }
            // Standard 44, 278727. Crossing occupied plots can reveal
            // an obstruction at the planned stop. Execute the transit
            // steps first, including the approach to a fogged tunnel exit
            // (68, 1659637), then update the path with the new sight.
            if !segment.is_empty()
                && (waypoint.unseen
                    || steps.first().is_some_and(|end| end.unseen)
                    || waypoint.tunnel && !observer.visible.contains(waypoint.plot.index()))
            {
                return Transition::Advance(SegmentEnd::Transit);
            }
            let to = waypoint.plot;
            // A supplied leg skips GeneratePath. Check its visible nodes
            // against the same restrictions, including civilians which
            // direct placement alone would otherwise capture.
            if let UnitOrders {
                operation:
                    Some(crate::state::Operation::Active(crate::state::UnitOperation::MoveTo {
                        destination,
                        mode,
                    })),
                ..
            } = unit.orders
            {
                // A friendly stack can put the first attack within reach.
                // Resume Update on that stack before entering the target,
                // including support units ordinary placement could overrun.
                if !segment.is_empty() && mode == MoveMode::Attack && to == destination {
                    return Transition::Advance(SegmentEnd::Transit);
                }
                let visible = observer.visible.contains(to.index());
                if visible
                    && observer.human_difficulty.is_none()
                    && self.state().board().feature(to).danger() != 0
                    && movement::search::off_target_axes(
                        self.state().board().geometry(),
                        to,
                        Some(destination),
                    )
                {
                    return Transition::Replan;
                }
                if (mode != MoveMode::Attack || to != destination)
                    && self.state().rules().unit(unit.kind).on_primary_layer()
                    && self.state().units_at(to).any(|id| {
                        self.state().units().get(id).is_some_and(|other| {
                            self.state().is_at_war(unit.owner, other.owner)
                                && self.state().rules().unit(other.kind).on_primary_layer()
                                && ((!visible && mode != MoveMode::Attack)
                                    || crate::visibility::sees_unit(self.state(), observer, other))
                        })
                    })
                {
                    // Placement checks hostile civilians even at a tunnel
                    // exit the mover cannot see. Pathfinding still cannot
                    // route around that hidden occupant.
                    // The first cached step already passed UpdatePathCache.
                    // A failed placement ends MoveTo instead of generating
                    // another path around the occupant (Windows 75, 1757883).
                    return if visible && !segment.is_empty() {
                        Transition::Replan
                    } else {
                        Transition::Interrupted
                    };
                }
            }
            if !waypoint.tunnel && cursor.select(self.state(), to).is_err() {
                return Transition::Replan;
            }
            let prepare =
                |pass| movement::prepare_from(self.state(), &cursor, to, pass, waypoint.tunnel);
            let step = prepare(false);
            let transit = matches!(step, Err(MoveError::BlockedByFriendlyStack));
            // Even a second occupied tile can be unaffordable after
            // disembarking. Keep the steps already taken (56, 2057650).
            match if transit { prepare(true) } else { step } {
                Ok(plan) if !transit => {
                    segment.push(plan);
                    return Transition::Advance(SegmentEnd::Stop);
                }
                Ok(plan) => {
                    // MoveTo ignores stacking on intermediate placements.
                    // The live budget can run out sooner than the path
                    // predicted after disembarking (Windows 53, 1310990).
                    if (plan.triggers_zoc || plan.cost >= cursor.current.movement) && leg.len() == 0
                    {
                        return Transition::Replan;
                    }
                    cursor.transit(self.state(), plan);
                    segment.push(plan);
                    if plan.triggers_zoc || cursor.current.movement.is_zero() {
                        return Transition::Advance(SegmentEnd::Stop);
                    }
                }
                // Movement::MoveTo ends the segment when the actual
                // price exceeds the remaining budget. Disembarking can
                // raise the cost of boarding again (Windows 53, 1027341).
                Err(MoveError::InsufficientMovement) => {
                    // Already traversed friendly stacks stay occupied until
                    // the closing overstack pass (Windows 53, 1049622).
                    return if segment.is_empty() {
                        Transition::Wait
                    } else {
                        Transition::Advance(SegmentEnd::Stop)
                    };
                }
                // A cached step can expose impassable terrain or a foreign
                // city beyond the original sight boundary. Failed Set clears
                // the path and ends MoveTo without generating a detour.
                Err(MoveError::Impassable | MoveError::BlockedByEnemy) if segment.is_empty() => {
                    return Transition::Interrupted;
                }
                Err(_) => return Transition::Replan,
            }
        }
        Transition::Replan
    }

    fn visible_enemies(&self, actor: PlayerId) -> impl Iterator<Item = UnitId> + '_ {
        let observer = self.state().players().get(actor).unwrap();
        self.state()
            .visible_units(&observer.visible)
            .filter(move |&id| {
                self.state().units().get(id).is_some_and(|u| {
                    self.state().is_at_war(actor, u.owner)
                        && crate::visibility::sees_unit(self.state(), observer, u)
                })
            })
    }

    pub(super) fn advance_unit_move_to(&mut self, actor: PlayerId, unit: UnitId, resumed: bool) {
        let Some(u) = self.state().units().get(unit) else {
            return;
        };
        let UnitOrders {
            operation:
                Some(crate::state::Operation::Active(crate::state::UnitOperation::MoveTo {
                    destination,
                    mode,
                })),
            ..
        } = u.orders
        else {
            return;
        };
        if u.owner != actor {
            return;
        }
        let u = *u;
        let mut w = self.reborrow();
        if !u.movement.is_zero() {
            // Each update wakes the other members, even without a path.
            // Standard 71598 clears the guard's Fortify when the settler
            // retries a stalled move during closing automation.
            for other in w.state().escort_group(unit).others(unit) {
                movement::orders::clear(&mut w, other, true);
            }
        }

        let projection = match mode {
            MoveMode::Explore {
                ignore_future_blockers,
            } => Some(MovementPolicy::explore(false, ignore_future_blockers)),
            MoveMode::Projected {
                known_only,
                avoid_land_danger,
                avoid_hostile,
            } => Some(MovementPolicy::projected(
                known_only,
                avoid_land_danger,
                avoid_hostile,
            )),
            MoveMode::Ordinary | MoveMode::AvoidDanger | MoveMode::Attack => None,
        };
        let player = self.state().players().get(actor).unwrap();
        let visible = player.visible.contains(destination.index());
        let in_fog = player.discovered.contains(destination.index()) && !visible;
        // TestMoveTo rejects occupied goals before generating a path.
        // Tactical orders check discovered tiles in fog (Online 48363,
        // Standard 37069). Ordinary AI moves also check unexplored goals,
        // including attack orders downgraded because the target is out of
        // sight (Standard 43386, 144907).
        let tactical = projection.is_some_and(|p| p.route.tactical());
        let ordinary = projection.is_none()
            && mode != MoveMode::Attack
            && player.human_difficulty.is_none()
            && !visible;
        // Placement checks defenders on the moving unit's layer. A
        // missionary can target an archer (45, 222728), but a foreign
        // missionary blocks a non-attack order even in fog (55, 502089).
        let state = self.state();
        let mover = state.rules().unit(u.kind);
        if (tactical || ordinary)
            && !u.movement.is_zero()
            && state.units_at(destination).any(|id| {
                let Some(v) = state.units().get(id) else {
                    return false;
                };
                let other = state.rules().unit(v.kind);
                actor != v.owner
                    && (mover.religious_strength > 0 && other.religious_strength > 0
                        || mover.on_primary_layer()
                            && other.on_primary_layer()
                            && (state.is_at_war(actor, v.owner)
                                || movement::orders::friendly_slot(state, &u, v)))
                    && (projection.is_some_and(|p| p.route.known_only())
                        || ordinary
                        || in_fog
                        || crate::visibility::sees_unit(state, player, v))
            })
        {
            movement::orders::clear(self, unit, true);
            return;
        }
        let order = if let Some(projection) = projection {
            projection
        } else if mode == MoveMode::AvoidDanger {
            MovementPolicy::SAFE
        } else if mode == MoveMode::Attack {
            if resumed && visible && self.move_attack_target(&u, destination) {
                // Closing automation cannot initiate combat. A route
                // waiting on costly terrain has no attack to cancel yet.
                // In Standard 169890 another scout invalidates the cached
                // path, so check the first step with the remaining moves.
                let mut query = movement::SpatialQueries::new(self.state(), actor);
                if query
                    .ordered(unit, destination, MovementPolicy::ATTACK)
                    .and_then(|path| path.first())
                    .is_some_and(|step| step.turn > 0)
                {
                    return;
                }
                movement::orders::clear(self, unit, true);
                return;
            }
            if visible || !resumed {
                MovementPolicy::ATTACK
            } else {
                MovementPolicy::MOVE
            }
        } else {
            MovementPolicy::MOVE
        };
        // MoveTo::Update checks the path twice on the push turn, including
        // during closing automation. Only an older order skips the first check.
        let carried = resumed && !self.state().unit_grants(unit).move_issued_this_turn;
        self.follow_route(actor, unit, destination, order, carried);
    }

    fn attack_mode(&self, u: &Unit) -> AttackMode {
        if self.state().rules().unit(u.kind).religious_strength > 0 {
            AttackMode::Theological
        } else {
            AttackMode::Melee
        }
    }

    fn move_attack_target(&self, u: &Unit, goal: PlotId) -> bool {
        let mode = self.attack_mode(u);
        crate::combat::check_attack_readiness(self.state(), u, mode).is_ok()
            && crate::combat::resolve_target_on_plot(self.state(), u.owner, mode, goal).is_some()
    }

    pub(super) fn advance_exploration(&mut self, actor: PlayerId, unit: UnitId) {
        let mut forbidden = Vec::new();
        loop {
            let Some(u) = self.state().units().get(unit) else {
                return;
            };
            if u.owner != actor
                || u.moved_into_zoc
                || u.movement.is_zero()
                || u.orders != UnitOrders::active(crate::state::UnitOperation::Explore)
            {
                return;
            }
            let from = u.plot;
            let Some(target) = movement::exploration::destination(self.state(), u, &forbidden)
            else {
                // XP2 completes only if no target was attempted. After
                // progress, danger or promotion pauses the operation with
                // movement left. Exhausting local choices spends the rest.
                let done = forbidden.is_empty();
                let paused = u.can_promote()
                    || u.escort.is_some()
                    || movement::SpatialQueries::new(self.state(), actor).take_observed_influence()
                        [from.index()]
                        > 0;
                if done {
                    self.complete_operation(unit);
                    self.advance_teleports(unit);
                } else if !paused {
                    self.reborrow()
                        .set_unit_movement(unit, MovementPoints::ZERO);
                }
                return;
            };
            forbidden.push(from);
            self.follow_route(actor, unit, target, MovementPolicy::EXPLORE, false);
            if self
                .state()
                .units()
                .get(unit)
                .is_some_and(|u| u.plot == from)
            {
                self.reborrow()
                    .set_unit_movement(unit, MovementPoints::ZERO);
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
        order: MovementPolicy<'static>,
        steps: &mut Vec<Waypoint>,
    ) {
        let (state, runtime) = self.split();
        let actor = cursor.owner;
        let visible = &state.players().get(actor).unwrap().visible;
        let mut query = movement::SpatialQueries::with_scratch(
            state,
            actor,
            std::mem::take(&mut runtime.spatial),
        );
        // PathValid reads the player's influence map even on replans.
        // Revealing a hostile or moving again does not refresh it.
        let initial = state.initial_danger.as_deref().filter(|_| {
            state.active_player() == actor
                && (order.avoids_capture()
                    || order.danger == Danger::Embarked
                        && state.rules().unit(cursor.kind).domain == c6_rules::Domain::Land)
        });
        let order = initial.map_or(order, |levels| {
            if order.danger == Danger::Embarked {
                order.avoiding_water(levels)
            } else {
                order.avoiding(levels)
            }
        });
        if let Some(path) = query.ordered(cursor.id, goal, order) {
            cache_route(steps, path, state.turn(), visible);
        }
        runtime.spatial = query.into_scratch(None);
    }

    fn follow_route(
        &mut self,
        actor: PlayerId,
        unit: UnitId,
        destination: PlotId,
        order: MovementPolicy<'static>,
        resumed: bool,
    ) {
        let mut route = Route {
            actor,
            unit,
            destination,
            order,
            steps: self.take_waypoints(unit),
            fallback: None,
            retry: false,
            reached_stop: false,
            resumed,
        };
        let mut end = self.with_route_buffers(|sim, buffers| {
            loop {
                let Some(&cursor) = sim.state().units().get(route.unit) else {
                    break Transition::Interrupted;
                };
                match sim.next_leg(&mut route, cursor, &mut buffers.segment) {
                    Transition::Replan => {
                        route.retry = true;
                        route.steps.clear();
                    }
                    Transition::Advance(stop) => {
                        route.retry = false;
                        match stop {
                            SegmentEnd::Stop => route.fallback = None,
                            SegmentEnd::Transit => {
                                route
                                    .fallback
                                    .get_or_insert(sim.state().formation_plot(&cursor));
                            }
                        }
                        if sim.advance_segment(
                            &mut route,
                            cursor,
                            &buffers.segment,
                            &mut buffers.spotted,
                        ) {
                            break Transition::Interrupted;
                        }
                    }
                    end => break end,
                }
            }
        });
        // MoveTo restores the last valid location on completion, not
        // when control merely ends this segment. Closing disperses any
        // remaining stack if the controller cancels the order.
        if !matches!(end, Transition::Wait) && self.recover_from_stack(&route) {
            end = Transition::Interrupted;
        }
        let Route { unit, steps, .. } = route;
        let mut world = self.reborrow();
        if order.route.automated_exploration()
            || world.units().get(unit).is_none_or(|u| u.owner != actor)
        {
            return;
        }
        if matches!(end, Transition::Wait) {
            if !steps.is_empty() && order.danger != Danger::Embarked {
                world.set_waypoints(unit, steps);
            }
        } else if matches!(
            world.unit(unit).orders,
            UnitOrders {
                operation: Some(crate::state::Operation::Active(
                    crate::state::UnitOperation::MoveTo { .. }
                )),
                ..
            }
        ) {
            world.complete_operation(unit);
            self.advance_teleports(unit);
        }
    }
    fn next_leg(
        &mut self,
        route: &mut Route,
        cursor: Unit,
        segment: &mut Vec<StepPlan>,
    ) -> Transition {
        let Route {
            unit,
            actor,
            destination,
            order,
            retry,
            ..
        } = *route;
        let attacking = order.route.attacking();
        if self.state().formation_plot(&cursor) == destination {
            return Transition::Complete;
        }
        // ContinueMission restarts only while the formation can
        // move. A control lock is separate from a spent escort.
        let locked =
            movement::formation_cursor(self.state(), cursor).map_or(true, |v| v.movement.is_zero());
        if locked
            && !(attacking
                && !cursor.movement.is_zero()
                && (self
                    .state()
                    .board()
                    .geometry()
                    .is_adjacent(cursor.plot, destination)
                    || movement::infrastructure::connected(self.state(), cursor.plot, destination)))
        {
            // An escort with no moves delays departure, but the settler
            // still has to find a safe route. Standard 71555 queues a
            // path for tomorrow. At 74817 every exit is dangerous.
            if order.avoids_capture() && !cursor.movement.is_zero() && route.steps.is_empty() {
                self.route_to(&cursor, destination, order, &mut route.steps);
                if route.steps.is_empty() {
                    return Transition::Complete;
                }
            }
            return Transition::Wait;
        }

        let checked_origin = self.replan(route, &cursor);
        let steps = &route.steps;
        let Some(next) = steps.last() else {
            return Transition::Complete;
        };
        if next.turn > self.state().turn() {
            return Transition::Wait;
        }
        // MoveTo::Update tests GetPathFirstNode. After a replan, that
        // can be an enemy at this turn's stop (Windows 56, 503616).
        if !checked_origin && attacking && !next.unseen {
            let mode = self.attack_mode(&cursor);
            if let Ok(plan) =
                crate::combat::prepare_unit_attack(self.state(), actor, unit, mode, next.plot)
            {
                crate::combat::apply_unit_attack(self, plan);
                return Transition::Complete;
            }
        }
        // MoveTo::Update calls IsEnemyAt even for civilians. It checks
        // the live district and the mover's own location layer before
        // taking the next cached step (54, 1660184 and 55, 1548115).
        if (attacking || !route.resumed)
            && crate::combat::enemy_at(self.state(), &cursor, next.plot)
        {
            // Update checked the origin before MoveTo generated this leg.
            // Placement can admit the civilian into an enemy city and then
            // reject its escort. No movement is debited on a failed Set.
            if checked_origin && cursor.escort.is_some() {
                movement::placement::place_valid_prefix(self, unit, next.plot);
            }
            return Transition::Complete;
        }
        if locked {
            return Transition::Wait;
        }

        match self.prepare_segment(cursor, steps, segment) {
            Transition::Replan if retry => Transition::Interrupted,
            next => next,
        }
    }
    /// True when Update checked a one-node path and only Movement::MoveTo
    /// saw the new first step (Windows 55, 2113072).
    fn replan(&mut self, route: &mut Route, cursor: &Unit) -> bool {
        let Route {
            actor,
            destination,
            order,
            retry,
            ..
        } = *route;
        let steps = &mut route.steps;
        let second_check = !route.resumed || order.route.attacking();
        let mut new_path = std::mem::take(&mut route.reached_stop) || (steps.is_empty() && !retry);
        // UpdatePathCache first retries a newly visible destination.
        // At the old visibility boundary try this turn's stop, then
        // fall back to the original goal if that stop became illegal.
        let visible = &self.state().players().get(actor).unwrap().visible;
        if let Some(stop) = steps
            .first()
            .filter(|p| p.unseen && visible.contains(p.plot.index()))
            .map(|p| p.plot)
        {
            new_path = true;
            // The cached path can already end at an intermediate turn
            // stop. UpdatePathCache retries that endpoint first.
            steps.clear();
            if stop != destination {
                self.route_to(cursor, stop, order, steps);
            }
        } else if steps
            .last()
            .is_some_and(|p| p.unseen && p.turn > self.state().turn())
        {
            // GetTurnDest(1) returns the origin. On the issuing turn or
            // with attack permission, MoveTo::Update already tested the
            // path, so Movement::MoveTo retries the original goal. A
            // continuing move uses the single node directly (53, 956621).
            steps.clear();
            if second_check {
                self.route_to(cursor, destination, order, steps);
                return true;
            }
            self.wait_at_origin(cursor, steps);
            return false;
        } else if steps
            .last()
            .is_some_and(|p| p.unseen && p.turn <= self.state().turn())
        {
            self.route_to_turn_stop(cursor, destination, order, steps);
        }
        if steps.is_empty() {
            // A rejected live step may reveal a nearby obstacle. Refresh
            // this observer before replanning, without exposing a distant
            // hidden blocker through the route or the order's success.
            if retry {
                crate::visibility::refresh_player_mask(
                    self,
                    c6_core::BitMask64::bit(actor.index()),
                );
            }
            self.route_to(cursor, destination, order, steps);
        }
        // Movement checks the path generated by Update, including one
        // rebuilt after sight of the endpoint. A tunnel can put the new
        // first step back in fog immediately (Windows 68, 2265057).
        if new_path && second_check && steps.last().is_some_and(|p| p.unseen) {
            self.route_to_turn_stop(cursor, destination, order, steps);
            if steps.is_empty() {
                self.route_to(cursor, destination, order, steps);
            }
        }
        false
    }

    // Movement::MoveTo checks the cache again before the first step.
    // A stop reached with moves left can reveal a better onward path.
    fn route_to_turn_stop(
        &mut self,
        cursor: &Unit,
        destination: PlotId,
        order: MovementPolicy<'static>,
        steps: &mut Vec<Waypoint>,
    ) {
        let Some(stop) = steps.iter().find(|p| p.turn <= self.state().turn()) else {
            self.wait_at_origin(cursor, steps);
            return;
        };
        let plot = stop.plot;
        steps.clear();
        if plot != destination {
            self.route_to(cursor, plot, order, steps);
        }
    }

    fn wait_at_origin(&self, cursor: &Unit, steps: &mut Vec<Waypoint>) {
        steps.clear();
        steps.push(Waypoint {
            plot: self.state().formation_plot(cursor),
            turn: self.state().turn(),
            tunnel: false,
            unseen: false,
        });
    }

    /// Finish transit over friendly stacks even after contact interrupts the order.
    fn advance_segment(
        &mut self,
        route: &mut Route,
        cursor: Unit,
        segment: &[StepPlan],
        spotted: &mut Vec<UnitId>,
    ) -> bool {
        let Route {
            actor,
            destination,
            order,
            ..
        } = *route;
        let mut unit = route.unit;
        let steps = &mut route.steps;
        let exploring = order.route.automated_exploration();
        let player = self.state().players().get(actor).unwrap();
        let tactical = player.computer_difficulty().is_some()
            || player.kind == crate::state::PlayerKind::CityState;
        // An issued attack already identified the target. Losing and
        // regaining sight en route does not cancel it (Windows 52, 1681021).
        let halt_on_contact = !exploring
            && player.kind != crate::state::PlayerKind::Barbarian
            && !(tactical && order.route.attacking());
        let mut interrupted = false;
        let mut landed = false;
        for (index, mut step) in segment.iter().copied().enumerate() {
            steps.pop();
            landed |= step.parked;
            if step.unit != unit {
                unit = step.unit;
                self.set_unit_orders(
                    unit,
                    UnitOrders::active(crate::state::UnitOperation::MoveTo {
                        destination,
                        mode: match cursor.orders.kind() {
                            Some(crate::state::UnitOperation::MoveTo { mode, .. }) => mode,
                            _ => MoveMode::Ordinary,
                        },
                    }),
                );
            }
            if halt_on_contact && !interrupted {
                spotted.clear();
                spotted.extend(self.visible_enemies(actor));
            }
            let mut w = self.reborrow();
            // Crossing an occupied tile can reveal a controller that
            // wasn't visible when the segment was checked.
            if index > 0 {
                let state = w.state();
                step.charge_control(
                    state,
                    state.units().get(unit).unwrap(),
                    index + 1 < segment.len(),
                );
            }
            movement::apply_step(&mut w, step);

            // Reveal every crossed footprint, including transit-only
            // friendly stacks. Never strand a formation on a stack.
            super::turn::align_minors(&mut w);
            interrupted = interrupted
                || halt_on_contact
                    && self.visible_enemies(actor).any(|id| {
                        !spotted.contains(&id)
                            && (!tactical
                                || self.state().units().get(id).is_some_and(|u| {
                                    // Standard 45, 277013. Revealing a hostile
                                    // archer on the goal does not obstruct a
                                    // missionary on the religious layer.
                                    u.plot == destination
                                        && self.state().rules().unit(u.kind).layer_mask()
                                            == self.state().rules().unit(cursor.kind).layer_mask()
                                }))
                    });

            // Forced relocation can clear the operation. Never restore
            // a cleared route from its old waypoints.
            if self
                .state()
                .units()
                .get(unit)
                .is_none_or(|u| u.owner != actor || u.plot != step.to || !u.has_pending_operation())
            {
                steps.clear();
                interrupted = true;
                break;
            }
            // MoveTo checks the live formation lock before each step.
            // Sight at a tunnel exit can reveal control even in transit
            // across an occupied plot. Keep the remaining order queued.
            if self.state().units().get(unit).unwrap().moved_into_zoc {
                break;
            }
        }
        route.reached_stop = steps.is_empty();
        // The naval route may have assumed water in unexplored territory.
        // Replan from the actual landing with the remaining members.
        // A tactical step can reveal a detour around a stack or rough
        // terrain before tomorrow's first waypoint (Standard 45,
        // 163676 and 171667). Preserve waits planned in sight and those
        // inherited on resumption (45, 51094 and 44, 117191).
        if landed
            || order.danger == Danger::Embarked
                && steps.last().is_some_and(|next| {
                    next.unseen
                        && next.turn > self.state().turn()
                        && self
                            .state()
                            .players()
                            .get(actor)
                            .unwrap()
                            .visible
                            .contains(next.plot.index())
                })
        {
            steps.clear();
        }

        route.unit = unit;
        interrupted
    }

    fn recover_from_stack(&mut self, route: &Route) -> bool {
        let Route {
            fallback,
            unit,
            actor,
            ..
        } = *route;
        // If neither the planned stop nor the original goal was reachable
        // from the stack, place the unit back at its last legal stop. The
        // movement spent and tiles revealed in transit are retained.
        if let Some(to) = fallback
            && let Some(u) = self.state().units().get(unit)
            && u.owner == actor
            // A rival Missionary does not count as a friendly stack, but
            // still rules out ending an attack there (Windows 70, 2354858).
            && (movement::orders::crowded(self.state(), u)
                || !movement::placement::valid_at(self.state(), u, u.plot))
        {
            let mut w = self.reborrow();
            movement::placement::relocate(&mut w, unit, to);
            #[cfg(test)]
            if let Some(steps) = &mut w.runtime_mut().traced_steps {
                steps.push(to);
            }

            super::turn::align_minors(&mut w);

            return true;
        }
        false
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
