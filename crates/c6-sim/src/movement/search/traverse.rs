use super::*;
impl Query<'_> {
    pub(super) fn traverse<const SINGLE: bool, const SOLO: bool, const ORDERED: bool>(
        &self,
        a: Arrival,
        initial: bool,
        to: PlotId,
        mut edge: Edge,
        mut accept: impl FnMut(Arrival, Mp),
    ) {
        // Formation movement checks the *parent's* turn. This includes
        // the edge out of a first-turn stop that requires a refill.
        if a.turn == 0
            && self.avoid.is_some_and(|risk| {
                risk.levels[to.index()] != 0 && (!risk.water_only || edge.to.water())
            })
        {
            return;
        }
        if SINGLE && self.ranged_influence {
            edge.occupants = Default::default();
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
            && self.projection.is_some_and(|p| p.can_attack())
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
        let Some((step, after_first)) = (if SOLO
            && !tunnel
            && edge.guarded.is_none()
            && edge.occupants == Default::default()
            && self.nav.explored(a.plot)
            && self.nav.explored(to)
            && embarked == active.lead.embarked_at(edge.from)
            && let Some(costs) = &self.costs
        {
            if active.lead.denied(edge) {
                return;
            }
            let raw = costs[a.plot.index()][edge.dir];
            if raw == u16::MAX {
                return;
            }
            Some((
                super::super::profile::TerrainStep {
                    cost: Mp::from_q8(raw.into()),
                    next_embarked: active.lead.embarked_at(edge.to),
                },
                false,
            ))
        } else {
            match self.projection {
                Some(policy) => policy.step::<SOLO>(self, active, a, to, edge, embarked),
                None if SOLO => active
                    .lead
                    .step(edge, embarked, true)
                    .ok()
                    .map(|step| (step, false)),
                None => active.step(edge, embarked).map(|step| (step, false)),
            }
        }) else {
            return;
        };
        // Orders test control in the starting domain, even after a crossing.
        // Planning uses it only for refills and restricting the next child.
        let initial_water = self.profile.lead.started_embarked;
        let slowed = if ORDERED {
            (self.nav.explored(a.plot) || self.nav.explored(to))
                && self.nav.in_control_zone(&self.profile, to, initial_water)
        } else {
            self.nav.in_control_zone(active, to, step.next_embarked)
        };
        let lock = slowed
            && !(ORDERED
                && (self.planning()
                    || self.goal.is_some_and(|goal| {
                        self.nav.destination_exempts(
                            self.geom,
                            &self.profile,
                            to,
                            initial_water,
                            goal,
                        )
                    })));
        // On a crossing, ordinary reach prices the step before placement
        // but applies the movement lock in the arrival domain.
        let exhaust = (if !ORDERED && embarked != step.next_embarked {
            self.nav.in_control_zone(active, to, embarked)
        } else {
            lock
        }) && !active.moving_members().any(|m| m.projects_attack);
        // The first landing detaches ships before charging the edge.
        let fresh = if split && initial {
            self.landing_start
        } else {
            self.fresh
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
            && self.projection.is_some_and(|p| p.can_attack())
            && self.goal == Some(to)
            && !tunnel
            && (edge.guarded == Some(true)
                || edge.occupants.defender(active.formations)
                || active.lead.stack == c6_rules::UnitDef::RELIGIOUS
                    && edge.occupants.foreign_religious());
        // XP2 charges the parent's exit cost only inside this search.
        // MoveTo prices actual placement independently, even on cached paths.
        let cost = step.cost + a.exit_cost;
        if attack {
            let order = self.projection.as_ref().unwrap();
            if initial && available.is_zero() {
                // A new operation in ZoC can still test the adjacent
                // attack node. Never unlock an ordinary departure.
                if let Ok(group) = super::super::escorts::balance_in(
                    order.rules,
                    order.state,
                    *order.u,
                    NavView::Actual,
                ) && group.moved_into_zoc
                {
                    available = group.movement;
                }
            }
            let fresh = a.unit_remaining.is_some_and(Mp::is_zero);
            if !order.valid_attack(a, to, fresh.then(|| self.lead_refill(a))) {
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
            let remaining = if lock || exhaust { Mp::ZERO } else { mp - cost };
            let exit_cost = if !remaining.is_zero()
                && edge.from.water() != edge.to.water()
                && self.water::<SOLO>(a.plot, a.embarked)
                    != self.water::<SOLO>(to, step.next_embarked)
            {
                mp - self.profile.path_base(edge.to.water())
            } else {
                Mp::ZERO
            };
            Arrival {
                plot: to,
                turn,
                remaining,
                unit_remaining: if split && self.profile.naval_lead() {
                    None
                } else {
                    a.unit_remaining.map(|balance| {
                        let pool = if turn == a.turn {
                            balance
                        } else {
                            self.lead_refill(a)
                        };
                        // Path timing retains the exit charge, but placement
                        // caps the member before paying the live step.
                        let pool = if a.embarked != step.next_embarked {
                            pool.min(self.lead_refill(Arrival {
                                plot: to,
                                embarked: step.next_embarked,
                                ..a
                            }))
                        } else {
                            pool
                        };
                        // MoveTo prices the step again. A parent's exit
                        // cost affects path timing but never personal MP.
                        pool - if exhaust {
                            step.cost.max(mp)
                        } else {
                            step.cost
                        }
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
                    Some(if lock { Mp::ZERO } else { land - cost })
                },
            }
        };
        // XP2 adds occupied intermediate tiles even on a later turn
        // (Standard 73663). They participate in tie breaking but cannot
        // be used to refill or end the order.
        let ordered = ORDERED && !self.planning();
        let intermediate = ordered && self.goal != Some(to);
        if now {
            let next = arrive(a.turn, available, cost);
            // Ranged influence needs formation MP after paying the edge
            // (Standard 44, 131174). Check before a zone of control locks
            // movement: the escort can still fire (Standard 43, 209780).
            if SINGLE && self.ranged_influence && cost >= available {
                return;
            }
            // A last formation MP can still leave the attacker ready.
            if SINGLE && self.attack_reach && next.unit_remaining.is_none_or(Mp::is_zero) {
                return;
            }
            // PathValid checks an intermediate stack when leaving
            // it. Keep a blocked first-turn arrival in the search so a
            // slower detour cannot replace it with a future arrival.
            // It can neither refill here nor complete a move here.
            // Report blocked goals too so the ordered search can stop.
            if can_stop || next.remaining > next.exit_cost || ordered {
                accept(next, if lock { available } else { cost.min(available) });
            }
        }
        if SINGLE || ORDERED && now || !a.can_stop || self.bound.is_some_and(|n| a.turn + 1 >= n) {
            return;
        }
        if ORDERED && !available.is_zero() {
            // An unaffordable step increments the arrival turn with
            // zero MP. A voluntary end instead uses the partial node.
            let next = arrive(a.turn + 1, Mp::ZERO, cost);
            if next.can_stop || intermediate {
                accept(next, cost);
            }
            return;
        }
        let refill = if ORDERED && edge.from.water() != edge.to.water() {
            // CalculateMovementPoints refills in the destination domain,
            // except when a control zone slows this crossing.
            self.profile.path_base(if slowed {
                edge.from.water()
            } else {
                edge.to.water()
            })
        } else if ORDERED && self.planning() && !slowed {
            self.allowance::<SOLO>(a.plot, self.water::<SOLO>(to, step.next_embarked), detached)
        } else if split {
            self.allowance::<SOLO>(a.plot, embarked, true)
        } else {
            self.refill::<SOLO>(a)
        };
        // CalculateMovementPoints keeps the child on the next turn
        // even if a ship has no land allowance at a hostile city.
        if refill.is_zero() && !(ORDERED && self.planning() && edge.guarded == Some(true)) {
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
        // XP2 partial nodes copy the parent's exit cost. A new
        // activation's independent tactical query has no parent.
        let price = if ORDERED { cost } else { step.cost };
        let next = arrive(a.turn + 1, refill, price);
        if next.can_stop || next.remaining > next.exit_cost || intermediate {
            accept(next, if lock { refill } else { price.min(refill) });
        }
    }
}
