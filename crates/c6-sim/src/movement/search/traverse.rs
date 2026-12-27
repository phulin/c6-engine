use super::*;
impl Query<'_> {
    pub(super) fn traverse<const SINGLE: bool, const SOLO: bool, const ORDERED: bool>(
        &self,
        a: Arrival,
        initial: bool,
        to: PlotId,
        edge: Edge,
        mut accept: impl FnMut(Arrival, Mp),
    ) {
        // Formation movement checks the *parent's* turn. This includes
        // the edge out of a first-turn stop that requires a refill.
        if a.turn == 0
            && self.avoid.is_some_and(|(levels, water_only)| {
                levels[to.index()] != 0 && (!water_only || edge.to.water())
            })
        {
            return;
        }
        let tunnel = edge.dir == 6;
        let split = !SOLO && a.land_remaining.is_some() && edge.to.land() && !edge.to.sea();
        if !SOLO && tunnel && a.land_remaining.is_some()
            || split && self.attack_reach && self.profile.naval_lead()
        {
            return;
        }
        // Attacking is resolved before an ordinary step could detach a ship.
        if split
            && self.projection.is_some_and(|p| p.attack.is_some())
            && self.goal == Some(to)
            && (edge.guarded == Some(true) || edge.occupants.enemy(self.profile.formations))
        {
            return;
        }
        let detached = SOLO || a.land_remaining.is_none() || split;
        let active = if !SOLO && detached {
            self.landing.as_deref().map_or(&self.profile, |v| &v.0)
        } else {
            &self.profile
        };
        if split
            && !a.can_stop
            && self
                .nav
                .occupied(self.profile.formations & !active.formations, a.plot)
        {
            return;
        }
        let embarked = if split { !edge.from.land() } else { a.embarked };
        let can_stop = ORDERED && self.planning() || !edge.occupants.conflict(active.formations);
        if !can_stop && self.projection.is_none() && self.goal == Some(to) {
            return;
        }
        let Some((mut step, after_first)) = (match self.projection {
            Some(policy) => policy.step::<SOLO>(self, active, a.plot, to, edge, embarked),
            None => self
                .nav
                .step_edge::<SOLO>(active, edge, to, embarked)
                .map(|step| (step, false)),
        }) else {
            return;
        };
        // Planning's 0x800 keeps the normal edge price in a control
        // zone. BreadthFirstPathValid instead restricts the next child
        // to a forced combat stop. Refill still checks the original zone.
        let slowed = step.triggers_zoc;
        if ORDERED && self.planning() {
            step.triggers_zoc = false;
        }
        // The pathfinder can price the approach to its destination at
        // normal cost. Live placement still sets a movement lock, which
        // the final attack operation tests only after attempting combat.
        if ORDERED
            && step.triggers_zoc
            && self.goal.is_some_and(|goal| {
                self.nav
                    .destination_exempts(self.geom, active, to, step.next_embarked, goal)
            })
        {
            step.triggers_zoc = false;
        }
        // The first landing detaches ships before charging the edge.
        // A newly joined ship may already have moved or owe an exit cost.
        let (fresh, exit) = if split && initial {
            self.landing_start
        } else {
            (self.fresh, a.exit_cost)
        };
        let full = initial && fresh;
        let mut available = if split {
            a.land_remaining.unwrap()
        } else {
            a.remaining
        };
        // TestAttackInto uses the ordered member. The node's arrival
        // turn still comes from CalculateMovementPoints for the formation.
        // A personal action cannot pay for a missing formation step.
        let attack = ORDERED
            && self.projection.is_some_and(|p| p.attack.is_some())
            && self.goal == Some(to)
            && !tunnel
            && (edge.guarded == Some(true)
                || edge.occupants.defender(active.formations)
                || active.lead.stack == c6_rules::UnitDef::RELIGIOUS
                    && edge.occupants.foreign_religious());
        // CalculateMovementPoints starts a new path with zero exit
        // cost. Only an approach earlier in this route contributes an
        // exit charge to the attack node. Resolution prices the edge
        // separately, without moving through the ordinary step handler.
        let cost = if attack && initial {
            step.cost
        } else {
            step.cost + exit
        };
        if attack {
            let order = self.projection.unwrap().attack.unwrap();
            if initial && available.is_zero() {
                // A new operation in ZoC can still test the adjacent
                // attack node. Never unlock an ordinary departure.
                if let Ok(group) = super::super::escorts::balance_in(
                    order.r,
                    order.state,
                    *order.u,
                    NavView::Actual,
                ) && group.moved_into_zoc
                {
                    available = group.movement;
                }
            }
            let fresh = a.unit_remaining.is_some_and(Mp::is_zero);
            if !order.valid(a, to, fresh.then(|| self.lead_refill(a))) {
                return;
            }
            if fresh && !available.is_zero() {
                return;
            }
        }
        let now = (!split || !a.remaining.is_zero())
            && !available.is_zero()
            && (available >= cost || full);
        // Formation movement checks the arrival turn for the blocker
        // exemption, unlike the departure turn used by danger checks.
        if after_first && now && a.turn == 0 {
            return;
        }
        let can_stop = can_stop || self.ignore_future() && a.turn > 0;
        let arrive = |turn: u32, mp: Mp, cost: Mp| {
            let remaining = if step.triggers_zoc {
                Mp::ZERO
            } else {
                mp - cost
            };
            let exit_cost = if !remaining.is_zero()
                && self.water::<SOLO>(a.plot, a.embarked)
                    != self.water::<SOLO>(to, step.next_embarked)
            {
                mp - self.allowance::<SOLO>(
                    a.plot,
                    self.water::<SOLO>(to, step.next_embarked),
                    detached,
                )
            } else {
                Mp::ZERO
            };
            Arrival {
                plot: to,
                turn,
                remaining,
                unit_remaining: if SOLO {
                    Some(if step.triggers_zoc && active.lead.projects_attack {
                        mp - cost
                    } else {
                        remaining
                    })
                } else if split && self.profile.naval_lead() {
                    None
                } else {
                    a.unit_remaining.map(|balance| {
                        if step.triggers_zoc && !active.moving_members().any(|m| m.projects_attack)
                        {
                            return Mp::ZERO;
                        }
                        let pool = if turn == a.turn {
                            balance
                        } else {
                            self.lead_refill(a)
                        };
                        pool - cost
                    })
                },
                exit_cost,
                embarked: step.next_embarked,
                tunnel,
                can_stop: can_stop || self.ignore_future() && turn > 0,
                land_remaining: if detached {
                    None
                } else {
                    let land = if turn == a.turn {
                        a.land_remaining.unwrap()
                    } else {
                        self.allowance::<SOLO>(a.plot, self.water::<SOLO>(a.plot, a.embarked), true)
                    };
                    Some(if step.triggers_zoc {
                        Mp::ZERO
                    } else {
                        land - cost
                    })
                },
            }
        };
        if now {
            let next = arrive(a.turn, available, cost);
            // A last formation MP can still leave the attacker ready.
            if SINGLE && self.attack_reach && next.unit_remaining.is_none_or(Mp::is_zero) {
                return;
            }
            if can_stop || next.remaining > next.exit_cost {
                accept(
                    next,
                    if step.triggers_zoc {
                        available
                    } else {
                        cost.min(available)
                    },
                );
            }
        }
        if SINGLE || ORDERED && now || !a.can_stop || self.bound.is_some_and(|n| a.turn + 1 >= n) {
            return;
        }
        if ORDERED && !available.is_zero() {
            // An unaffordable step increments the arrival turn with
            // zero MP. A voluntary end instead uses the partial node.
            let next = arrive(a.turn + 1, Mp::ZERO, cost);
            if next.can_stop {
                accept(next, cost);
            }
            return;
        }
        let refill = if ORDERED && self.planning() && !slowed {
            self.allowance::<SOLO>(a.plot, self.water::<SOLO>(to, step.next_embarked), detached)
        } else if split {
            self.allowance::<SOLO>(a.plot, embarked, true)
        } else {
            self.refill::<SOLO>(a)
        };
        if refill.is_zero() {
            return;
        }
        // A voluntary wait can be essential before a friendly stack, or if
        // crossing to a slower domain would otherwise waste a larger refill.
        if now
            && can_stop
            && refill - step.cost
                <= self.allowance::<SOLO>(to, self.water::<SOLO>(to, step.next_embarked), detached)
        {
            return;
        }
        let next = arrive(a.turn + 1, refill, step.cost);
        if next.can_stop || next.remaining > next.exit_cost {
            accept(
                next,
                if step.triggers_zoc {
                    refill
                } else {
                    step.cost.min(refill)
                },
            );
        }
    }
}
