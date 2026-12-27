//! Minor tactical support assignments are collected together, then moved
//! in recruit order. EnterFormation is a separate command on arrival.
use super::*;
use c6_rules::FormationClass;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Pair {
    mover: UnitId,
    target: UnitId,
    destination: PlotId,
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Assignments {
    orders: Option<Vec<Pair>>,
    // The partner is marked processed, but remains on the tactical list
    // for actions such as promotion that do not test that flag.
    processed: Vec<UnitId>,
}

impl Assignments {
    pub(super) fn linked(&self, id: UnitId) -> bool {
        self.processed.contains(&id)
    }

    pub(super) fn link(
        &mut self,
        v: &PlayerView<'_>,
        mover: UnitId,
        target: UnitId,
    ) -> Option<Command> {
        let (guard, charge) =
            if v.rules().unit(v.own_unit(mover)?.kind).formation == FormationClass::Support {
                (target, mover)
            } else {
                (mover, target)
            };
        if !v.can_escort(guard, charge) {
            return None;
        }
        self.processed.push(target);
        Some(Command::Movement(MovementOrder::Escort { guard, charge }))
    }
}

impl MinorSeat {
    // Tactical::PlotSupportFormationMoves cannot borrow a guard from
    // another controller. A routine stationary guard can still assist.
    pub(in crate::npc) fn defense_reserved(&self, v: &PlayerView<'_>, id: UnitId) -> bool {
        match TacticalOrder::for_unit(v, &self.operations, id) {
            Some(Relief { .. }) => true,
            Some(Garrison { home_plot }) => self.operations.iter().any(|op| {
                matches!(op, crate::npc::NpcOperation::Relief { home_plot: p, .. } if *p == home_plot)
            }),
            _ => false,
        }
    }

    pub(super) fn support(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        if self.activation.formations.orders.is_none() {
            let mut orders = Vec::new();
            let mut settlers = Vec::new();
            for (id, u) in v.owned_units() {
                if v.rules().unit(u.kind).flags.can_found_city
                    && u.escort.is_none()
                    && self.activation.available(id)
                    && TacticalOrder::for_unit(v, &self.operations, id).is_none()
                {
                    settlers.push(u);
                }
            }
            for (id, u) in v.owned_units() {
                let d = v.rules().unit(u.kind);
                let support = d.formation == FormationClass::Support && u.escort.is_none();
                if (!support
                    && (settlers.is_empty() || d.domain != Domain::Land || !refuge::tactical(v, u)))
                    || u.movement.is_zero()
                    || !self.activation.available(id)
                    || (d.build_charges && u.charges > 0 && !d.great_person)
                    || matches!(
                        TacticalOrder::for_unit(v, &self.operations, id),
                        Some(Garrison { .. } | Relief { .. })
                    )
                {
                    continue;
                }
                let reach = q.reach(id, 2);
                let mut best = None;
                let mut best_strength = 0;
                let mut best_distance = 0;
                let mut consider = |other: &Unit, strength: i32| {
                    let plot = other.plot;
                    if plot == u.plot || reach.iter().any(|a| a.plot == plot && a.can_stop) {
                        if best.is_some() && strength <= best_strength {
                            return;
                        }
                        best_strength = strength;
                    } else {
                        if best_strength != 0 {
                            return;
                        }
                        let distance = v.distance(u.plot, plot);
                        if best.is_some() && distance >= best_distance {
                            return;
                        }
                        best_distance = distance;
                    }
                    best = Some(Pair {
                        mover: id,
                        target: other.id,
                        destination: plot,
                    });
                };
                if support {
                    for (other_id, other) in v.owned_units() {
                        if v.rules().unit(other.kind).domain != d.domain
                            || self.defense_reserved(v, other_id)
                        {
                            continue;
                        }
                        let strength = v.observed_weapon(other_id, AttackMode::Melee).unwrap_or(0);
                        if strength > 0
                            && !v
                                .formation_members(other_id)
                                .into_iter()
                                .flatten()
                                .any(|member| {
                                    v.own_unit(member).is_some_and(|m| {
                                        v.rules().unit(m.kind).formation == d.formation
                                    })
                                })
                        {
                            consider(other, strength);
                        }
                    }
                } else {
                    for other in &settlers {
                        consider(
                            other,
                            v.observed_weapon(other.id, AttackMode::Melee).unwrap_or(0),
                        );
                    }
                }
                orders.extend(best);
            }
            orders.reverse();
            self.activation.formations.orders = Some(orders);
        }
        while let Some(Pair {
            mover,
            target,
            destination,
        }) = self.activation.formations.orders.as_mut()?.pop()
        {
            let Some(unit) = v.own_unit(mover) else {
                continue;
            };
            if self.defense_reserved(v, target)
                || !self.activation.available(mover)
                || v.own_unit(target)
                    .is_none_or(|other| other.plot != destination)
            {
                continue;
            }
            self.activation.done.push(mover);
            if unit.plot == destination {
                if let Some(cmd) = self.activation.formations.link(v, mover, target) {
                    return Some(cmd);
                }
            } else if v.can_queue_move_to(mover, destination) {
                self.activation.queue(PendingStep::Escort {
                    unit: PendingActor::for_unit(v, &self.operations, mover),
                    to: destination,
                    target,
                });
                return Some(Command::Movement(MovementOrder::MoveTo {
                    unit: mover,
                    destination,
                }));
            }
        }
        None
    }
}
