use super::*;
use crate::movement::profile::TerrainStep;

/// A legal directed step before deciding which turn pays for it.
struct Crossing<'a> {
    from: Arrival,
    to: PlotId,
    edge: Edge,
    active: &'a UnitMoveProfile,
    step: TerrainStep,
    split: bool,
    can_stop: bool,
    after_first: bool,
}

impl Crossing<'_> {
    fn detached(&self) -> bool {
        self.split || self.from.land_remaining.is_none()
    }
    fn available(&self) -> Mp {
        if self.split {
            self.from.land_remaining.unwrap()
        } else {
            self.from.remaining
        }
    }
    fn affordable(&self, q: &Query<'_>, initial: bool, available: Mp, cost: Mp) -> bool {
        let full = initial && if self.split { q.landing_start } else { q.fresh };
        (!self.split || !self.from.remaining.is_zero())
            && !available.is_zero()
            && (available >= cost || full)
    }

    #[inline]
    fn arrive<const SOLO: bool>(
        &self,
        q: &Query<'_>,
        turn: u32,
        mp: Mp,
        cost: Mp,
        lock: bool,
        exhaust: bool,
    ) -> Arrival {
        let (a, to, edge, step) = (self.from, self.to, self.edge, self.step);
        let remaining = if lock || exhaust { Mp::ZERO } else { mp - cost };
        // Disembarking charges the physical shore even if the unit
        // already stood ashore on submerged land (53, 1683279).
        let exit_cost = if mp >= cost
            && self.active.lead.prices_shore(edge)
            // Formation::CanEmbark is the union of its members' abilities.
            // An admiral escorting a ship cannot disembark in a canal.
            && (self.active.lead.can_embark || self.active.partners().any(|m| m.can_embark))
        {
            mp - q.profile.path_base(edge.to.water())
        } else {
            Mp::ZERO
        };
        Arrival {
            plot: to,
            turn,
            remaining,
            unit_remaining: if self.split && q.profile.naval_lead() {
                None
            } else {
                a.unit_remaining.map(|balance| {
                    let pool = if turn == a.turn {
                        balance
                    } else {
                        q.lead_refill(a, a.embarked)
                    };
                    // Path timing retains the exit charge, but placement
                    // caps the member before paying the live step.
                    let pool = if a.embarked != step.next_embarked {
                        pool.min(q.lead_refill(
                            Arrival {
                                embarked: step.next_embarked,
                                ..a
                            },
                            a.embarked,
                        ))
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
            tunnel: edge.dir == 6,
            can_stop: self.can_stop
                || turn > 0 && q.projection.is_some_and(|p| p.policy.ignore_future),
            land_remaining: if self.detached() {
                None
            } else {
                let land = if turn == a.turn {
                    a.land_remaining.unwrap()
                } else {
                    q.allowance::<SOLO>(a.plot, q.water::<SOLO>(a.plot, a.embarked), true)
                };
                Some(if lock { Mp::ZERO } else { land - cost })
            },
        }
    }
}

impl Query<'_> {
    // PathValid tests the parent's turn, including an edge out of a
    // first-turn stop which requires a refill.
    #[inline]
    pub(super) fn exposed(&self, from: Arrival, to: PlotId, water: bool) -> bool {
        from.turn == 0
            && self
                .avoid
                .is_some_and(|risk| risk.levels[to.index()] != 0 && (!risk.water_only || water))
    }

    #[inline]
    fn crossing<const SOLO: bool>(
        &self,
        a: Arrival,
        to: PlotId,
        mut edge: Edge,
    ) -> Option<Crossing<'_>> {
        if self.military_influence.is_some() {
            edge.occupants = Default::default();
            // BreadthFirstPathValid admits a hostile city as a melee
            // endpoint. Its forced stop below prevents expanding past it.
            if edge.guarded == Some(true) {
                edge.guarded = None;
            }
        }
        if SOLO
            && edge.dir != 6
            && edge.guarded.is_none()
            && edge.occupants == Default::default()
            && self.nav.explored(a.plot)
            && self.nav.explored(to)
            && a.embarked == self.profile.lead.embarked_at(edge.from)
            && let Some(costs) = &self.costs
        {
            if self.profile.lead.denied(edge) {
                return None;
            }
            let raw = costs[a.plot.index()][edge.dir];
            if raw == u16::MAX {
                return None;
            }
            return Some(Crossing {
                from: a,
                to,
                edge,
                active: &self.profile,
                step: TerrainStep {
                    cost: Mp::from_q8(raw.into()),
                    next_embarked: self.profile.lead.embarked_at(edge.to),
                },
                split: false,
                can_stop: true,
                after_first: false,
            });
        }
        let tunnel = edge.dir == 6;
        let split = !SOLO && a.land_remaining.is_some() && edge.to.land() && !edge.to.sea();
        if !SOLO && tunnel && a.land_remaining.is_some()
            || split
                && (self.attack_reach || self.military_influence.is_some())
                && self.profile.naval_lead()
        {
            return None;
        }
        // Attacking is resolved before an ordinary step could detach a ship.
        if split
            && self.projection.is_some_and(|p| p.can_attack())
            && self.goal == Some(to)
            && (edge.guarded == Some(true) || edge.occupants.enemy(self.profile.formations))
        {
            return None;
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
            return None;
        }
        let embarked = if split { !edge.from.land() } else { a.embarked };
        let mut after_first = false;
        if let Some(policy) = &self.projection {
            after_first = policy.project_blockers(self, active, a, to, &mut edge)?;
        }
        let can_stop = self.planning()
            || self.projection.is_some_and(|m| m.policy.ignore_stacking)
            || !edge.occupants.conflict(active.formations);
        if !can_stop && self.projection.is_none() && self.goal == Some(to) {
            return None;
        }
        let step = if tunnel
            && self.projection.is_some_and(|order| {
                !order.revealed.contains(a.plot.index()) && !order.revealed.contains(to.index())
            }) {
            // Portal exits come from the live map, but between two
            // unknown plots PathValid skips terrain tests. Retain the
            // inferred surface until land is revealed (55, T415).
            if active
                .moving_members()
                .any(|m| m.domain == c6_rules::Domain::Sea)
            {
                return None;
            }
            TerrainStep {
                cost: Mp::ONE,
                next_embarked: embarked,
            }
        } else if SOLO {
            active.lead.step(edge, embarked, true).ok()?
        } else {
            active.step(edge, embarked)?
        };

        Some(Crossing {
            from: a,
            to,
            edge,
            active,
            step,
            split,
            can_stop,
            after_first,
        })
    }

    /// Ordered routes put voluntary waits in the queue. Each edge has
    /// only one arrival and charges the parent's exit cost even after a wait.
    #[inline]
    pub(super) fn ordered_step<const SOLO: bool>(
        &self,
        order: &Projection<'_>,
        a: Arrival,
        initial: bool,
        to: PlotId,
        edge: Edge,
        limit: Mp,
        slowed: bool,
    ) -> Option<(Arrival, Mp)> {
        let cross = self.crossing::<SOLO>(a, to, edge)?;
        let available = cross.available();
        let attack = order.can_attack()
            && self.goal == Some(to)
            && (edge.guarded == Some(true)
                || edge.occupants.defender(cross.active.formations)
                || cross.active.lead.stack == c6_rules::UnitDef::RELIGIOUS
                    && edge.occupants.foreign_religious());
        if attack {
            let fresh = a.unit_remaining.is_some_and(Mp::is_zero);
            if !order.valid_attack(a, to, fresh.then(|| self.lead_refill(a, a.embarked))) {
                return None;
            }
            if !order.policy.attacking() && fresh && !available.is_zero() {
                return None;
            }
        }

        // Orders check the starting domain even after crossing a shore.
        let water = self.profile.lead.started_embarked;
        let frontier =
            !order.revealed.contains(a.plot.index()) && !order.revealed.contains(to.index());
        // IsSlowedByZOC checks the final destination before choosing the
        // refill domain, even if the frontier hides the actual edge cost.
        let slowed = slowed
            && !self.goal.is_some_and(|goal| {
                self.nav
                    .destination_exempts(self.geom, &self.profile, to, water, goal)
                    // IsSlowedByZOC checks the live stack even in fog.
                    // A full approach cannot bypass the target's control.
                    && !(order.state.has_any_unit(to)
                        && order.stacked(self.profile.formations, to))
            });
        let lock = slowed && !frontier && !self.planning();
        // Between two unrevealed plots CalculateMovementPoints uses a
        // pending shore charge *instead of* the flat step (Windows 54,
        // 1029661). Known edges add it after the control-zone minimum.
        let cost = if frontier {
            if a.exit_cost.is_zero() {
                Mp::ONE
            } else {
                a.exit_cost
            }
        } else if lock {
            cross.step.cost.max(available) + a.exit_cost
        } else {
            cross.step.cost + a.exit_cost
        };
        let now = cross.affordable(self, initial, available, cost);
        if now {
            if cross.after_first && a.turn == 0 {
                return None;
            }
        } else if !a.can_stop || self.bound.is_some_and(|n| a.turn + 1 >= n) {
            return None;
        }

        let mp = if now {
            available
        } else if !available.is_zero() {
            // An unaffordable move advances the turn with no movement left.
            Mp::ZERO
        } else {
            // PathInitialize takes the minimum base moves in the priced domain.
            // Unit refills and ordinary reachability still use the live allowance.
            // Behind the frontier, CalculateMovementPoints still tests
            // control for the refill, then charges a flat step without
            // applying the lock. Use the actual shore (Windows 55, 887144).
            cross.active.path_base(if slowed && frontier {
                self.nav.beyond(a.plot).water()
            } else if slowed {
                edge.from.water()
            } else {
                edge.to.water()
            })
        };
        // A ship can enter a coastal city with a zero land allowance.
        // CalculateMovementPoints retains the full price on that turn.
        let price = if !now && mp.is_zero() {
            cost
        } else if lock {
            mp
        } else {
            cost.min(mp)
        };
        if price > limit {
            return None;
        }
        let exhaust = lock && !cross.active.moving_members().any(|m| m.projects_attack);
        let next = cross.arrive::<SOLO>(self, a.turn + u32::from(!now), mp, cost, lock, exhaust);
        // A blocked first-turn goal ends the order. Later occupied
        // intermediates still participate in queue tie breaking.
        (now || next.can_stop
            || self.goal != Some(to)
            || available.is_zero() && next.remaining > next.exit_cost)
            .then_some((next, price))
    }

    /// Reach and A* can keep both an immediate move and a later,
    /// better funded departure from the same plot.
    #[inline]
    pub(super) fn traverse<const SINGLE: bool, const SOLO: bool>(
        &self,
        s: &mut PathScratch,
        id: u32,
        label: Label,
        to: PlotId,
        edge: Edge,
    ) {
        let a = label.at;
        if self.exposed(a, to, edge.to.water()) {
            return;
        }
        // PathValid checks the staging plot when a visible defender
        // obstructs the path. A friendly stack allows transit but cannot
        // stage that attack (Windows 56, 315001).
        if let Some(mode) = self.military_influence
            && label.parent != NONE
            && (edge.occupants.defender(self.profile.formations)
                || edge.to.city()
                    && edge.guarded == Some(true)
                    && mode.visible.contains(to.index()))
            && self.nav.conflict(&self.profile, a.plot)
        {
            return;
        }
        let Some(cross) = self.crossing::<SOLO>(a, to, edge) else {
            return;
        };
        let available = cross.available();
        let cost = cross.step.cost + a.exit_cost;
        let now = cross.affordable(self, label.parent == NONE, available, cost);
        if SINGLE && !now {
            return;
        }
        // Charge the pre-placement domain and lock the arrival domain.
        let embarked = if cross.split {
            !edge.from.land()
        } else {
            a.embarked
        };
        let step = cross.step;
        let lock = self
            .nav
            .in_control_zone(cross.active, to, step.next_embarked);
        let exhaust = (if embarked != step.next_embarked {
            self.nav.in_control_zone(cross.active, to, embarked)
        } else {
            lock
        }) && !cross.active.moving_members().any(|m| m.projects_attack);
        if now {
            // BreadthFirstPathValid checks the district definition's HP,
            // including unfinished and pillaged sites, before PlotsOnly.
            let forced_stop =
                self.military_influence.is_some() && self.nav.hostile_fortification(to);
            let next =
                cross.arrive::<SOLO>(self, a.turn, available, cost, lock || forced_stop, exhaust);
            if SINGLE && self.attack_reach && next.unit_remaining.is_none_or(Mp::is_zero) {
                return;
            }
            if next.can_stop || next.remaining > next.exit_cost {
                s.insert::<SOLO>(self, next, id);
            }
        }
        if SINGLE || !a.can_stop || self.bound.is_some_and(|n| a.turn + 1 >= n) {
            return;
        }
        let refill = if cross.split {
            self.allowance::<SOLO>(a.plot, embarked, true)
        } else {
            self.refill::<SOLO>(a)
        };
        if refill.is_zero() {
            return;
        }
        // Waiting can improve a crossing or avoid stranding a unit on a friendly stack.
        if now
            && cross.can_stop
            && refill - step.cost
                <= self.allowance::<SOLO>(
                    to,
                    self.water::<SOLO>(to, step.next_embarked),
                    cross.detached(),
                )
        {
            return;
        }
        let next = cross.arrive::<SOLO>(self, a.turn + 1, refill, step.cost, lock, exhaust);
        if next.can_stop || next.remaining > next.exit_cost {
            s.insert::<SOLO>(self, next, id);
        }
    }
}
