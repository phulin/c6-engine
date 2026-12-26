//! Persistent movement orders. Only the chosen waypoints survive a checkpoint.
//! Validate one legal stop at a time, including every intervening friendly stack.
use super::{GameEvent, Simulator};
use crate::movement::{self, MoveError, NavView, StepPlan};
use c6_core::{MovementPoints, PlayerId, UnitId};
use c6_state::{StandingOrder, Unit, game::Waypoint};

impl Simulator {
    fn prepare_segment(&self, unit: Unit, steps: &[Waypoint], segment: &mut Vec<StepPlan>) -> bool {
        segment.clear();
        let Ok(mut cursor) = movement::formation_cursor(&self.state, unit) else {
            return false;
        };
        for &waypoint in steps.iter().rev() {
            if waypoint.turn > self.state.turn()
                || waypoint.plot.index() >= self.state.board().plot_count()
            {
                return false;
            }
            let to = waypoint.plot;
            let prepare = |pass| {
                movement::prepare_from(&self.rules, &self.state, &self.runtime, &cursor, to, pass)
            };
            let result = if waypoint.tunnel {
                movement::infrastructure::crossing_from(
                    &self.rules,
                    &self.state,
                    &self.runtime,
                    &cursor,
                    to,
                )
            } else {
                prepare(false)
            };
            match result {
                Ok(plan) => {
                    segment.push(plan);
                    return true;
                }
                Err(MoveError::BlockedByFriendlyStack) => {
                    let Ok(plan) = prepare(true) else {
                        return false;
                    };
                    if plan.triggers_zoc || plan.cost >= cursor.movement {
                        return false;
                    }
                    cursor.movement = cursor.movement - plan.cost;
                    cursor.plot = to;
                    cursor.exit_cost = plan.exit_cost;
                    cursor.embarked = plan.next_embarked;
                    cursor.has_moved = true;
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
        events: &mut Vec<GameEvent>,
    ) {
        let Some(u) = self.state.units().get(unit) else {
            return;
        };
        let StandingOrder::MoveTo { destination, .. } = u.standing_order else {
            return;
        };
        if u.owner != actor {
            return;
        }
        let domain = self.rules.unit(u.kind).domain;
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
        spotted.clear();
        spotted.extend(self.visible_enemies(actor));
        let mut retry = false;
        let mut complete = false;
        loop {
            let Some(&cursor) = self.state.units().get(unit) else {
                break;
            };
            if cursor.plot == destination {
                complete = true;
                break;
            }
            if cursor.movement == MovementPoints::ZERO {
                break;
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
                let view = NavView::Explore(actor, domain);
                let Some(path) = movement::route(
                    &self.rules,
                    &self.state,
                    &mut self.runtime,
                    unit,
                    destination,
                    view,
                    usize::MAX,
                ) else {
                    complete = true;
                    break;
                };
                let turn = self.state.turn();
                steps.extend(path.iter().rev().map(|a| Waypoint {
                    plot: a.plot,
                    turn: turn.saturating_add(a.turn),
                    tunnel: a.tunnel,
                }));
            }
            if steps.last().is_some_and(|p| p.turn > self.state.turn()) {
                break;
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
            for &step in &segment {
                let start = self.deltas.entries().len();
                steps.pop();
                let outcome = movement::apply_step(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    &self.runtime,
                    step,
                );
                self.runtime.sync_spatial(&self.state, &mut self.deltas);
                // Reveal every crossed footprint, including transit-only
                // friendly stacks. Never strand a formation on a stack.
                let displacement = crate::visibility::single_move(&self.deltas.entries()[start..]);
                let mut world = self.state.world_mut(&mut self.deltas);
                let observers = crate::visibility::recipients(
                    world.state(),
                    c6_core::BitMask64::bit(actor.index()),
                );
                if !displacement.is_some_and(|m| {
                    crate::visibility::refresh_move(
                        &self.rules,
                        &mut world,
                        &mut self.runtime,
                        observers,
                        m,
                    )
                }) {
                    crate::visibility::refresh_player_mask(
                        &self.rules,
                        &mut world,
                        &mut self.runtime,
                        observers,
                    );
                }
                interrupted |= self.visible_enemies(actor).any(|id| !spotted.contains(&id));
                self.runtime.sync_spatial(&self.state, &mut self.deltas);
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
            }
            if interrupted {
                complete = true;
                break;
            }
        }
        self.runtime.scratch.spotted = spotted;
        self.runtime.scratch.segment = segment;
        let mut world = self.state.world_mut(&mut self.deltas);
        if complete {
            world.edit_unit(unit, |u| u.standing_order = StandingOrder::None);
        } else if !steps.is_empty() {
            world.set_waypoints(unit, steps);
        }
    }
}
