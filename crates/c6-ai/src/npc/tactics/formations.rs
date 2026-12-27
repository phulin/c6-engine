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
    siege: Vec<(c6_core::CityId, Pair)>,
    // The partner is marked processed, but remains on the tactical list
    // for actions such as promotion that do not test that flag.
    processed: Vec<UnitId>,
}

impl Assignments {
    pub(super) fn clear_siege(&mut self) {
        self.siege.clear();
    }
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
        v.own_unit(id).is_some() && crate::npc::NpcOperation::defender(&self.operations, id)
    }

    pub(super) fn support(&mut self, v: &PlayerView<'_>) -> Option<Command> {
        if self.activation.formations.orders.is_none() {
            let mut orders = Vec::new();
            let mut settlers = Vec::new();
            for (id, u) in v.units_in_slot_order() {
                if v.rules().unit(u.kind).flags.can_found_city
                    && u.escort.is_none()
                    && self.activation.available(id)
                    && TacticalOrder::for_unit(v, &self.operations, id).is_none()
                {
                    settlers.push(u);
                }
            }
            for (id, u) in v.units_in_slot_order() {
                let d = v.rules().unit(u.kind);
                let support = d.formation == FormationClass::Support && u.escort.is_none();
                if (!support
                    && (settlers.is_empty() || d.domain != Domain::Land || !refuge::tactical(v, u)))
                    || u.movement.is_zero()
                    || !self.activation.available(id)
                    || (d.build_charges && u.charges > 0 && !d.great_person)
                    || matches!(
                        TacticalOrder::for_unit(v, &self.operations, id),
                        Some(Garrison { .. } | Relief { .. } | CityAssault(_))
                    )
                {
                    continue;
                }
                let plans = &self.activation.battle.plans;
                if plans.stops(id).is_empty() {
                    continue;
                }
                let mut best = None;
                let mut best_strength = 0;
                let mut best_distance = 0;
                let mut consider = |other: &Unit, strength: i32| {
                    let plot = other.plot;
                    if plans.reaches(id, plot, 2) {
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
                    for (other_id, other) in v.units_in_slot_order() {
                        if v.rules().unit(other.kind).domain != d.domain
                            || self.defense_reserved(v, other_id)
                            || matches!(
                                TacticalOrder::for_unit(v, &self.operations, other_id),
                                Some(CityAssault(_))
                            )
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

// Siege City Assault node 13 runs only while assembling. Match each
// support to a melee member of this team at the support's own location.
// A match more than one turn away keeps the rally node running.
impl Activation {
    pub(in crate::npc) fn match_siege(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        f: &crate::npc::AssaultForce,
    ) -> bool {
        let mut ready = true;
        let members = f
            .units
            .iter()
            .filter_map(|&id| v.own_unit(id))
            .filter(|u| u.escort.is_none());
        for charge in members
            .clone()
            .filter(|u| v.rules().unit(u.kind).formation == FormationClass::Support)
        {
            let best = members
                .clone()
                .filter_map(|guard| {
                    let d = v.rules().unit(guard.kind);
                    if d.formation != FormationClass::LandCombat
                        || d.ranged > 0
                        || d.bombard > 0
                        || d.promotion_class == c6_rules::UnitClass::Recon
                    {
                        return None;
                    }
                    if guard.plot == charge.plot {
                        return Some((0, 0, guard.id));
                    }
                    let stop = q
                        .reach(guard.id, 2)
                        .iter()
                        .find(|a| a.can_stop && a.plot == charge.plot)?;
                    Some((stop.turn + 1, stop.remaining.q8(), guard.id))
                })
                .min_by_key(|&(turn, moves, _)| (turn, moves));
            if let Some((turn, _, guard)) = best {
                ready &= turn <= 1;
                self.formations.siege.push((
                    f.proposal.target,
                    Pair {
                        mover: guard,
                        target: charge.id,
                        destination: charge.plot,
                    },
                ));
            }
        }
        self.formations.siege.sort_by_key(|(_, pair)| {
            v.player()
                .units_in_slot_order()
                .position(|id| id == pair.mover || id == pair.target)
        });
        ready
    }
}

impl MinorSeat {
    pub(super) fn siege_formations(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        while !self.activation.formations.siege.is_empty() {
            let (
                city,
                Pair {
                    mover,
                    target,
                    destination,
                },
            ) = self.activation.formations.siege.remove(0);
            let Some(CityAssault(f)) = TacticalOrder::for_unit(v, &self.operations, mover) else {
                continue;
            };
            if f.proposal.target != city
                || !f.units.contains(&target)
                || !self.activation.available(mover)
                || !self.activation.available(target)
                || v.own_unit(target)
                    .is_none_or(|u| u.plot != destination || u.escort.is_some())
            {
                continue;
            }
            let Some(guard) = v.own_unit(mover).filter(|u| u.escort.is_none()) else {
                continue;
            };
            if guard.plot == destination {
                if let Some(cmd) = self.activation.formations.link(v, mover, target) {
                    return Some(cmd);
                }
                continue;
            }
            if !q
                .reach(mover, 2)
                .iter()
                .any(|a| a.can_stop && a.plot == destination)
            {
                continue;
            }
            if let Some(cmd) = q
                .take_path_to(mover, destination)
                .and_then(|path| movement(v, guard, path))
            {
                self.activation.done.push(mover);
                if PendingStep::destination(&cmd) == Some(destination) {
                    self.activation.queue(PendingStep::Escort {
                        unit: PendingActor::for_unit(v, &self.operations, mover),
                        to: destination,
                        target,
                    });
                }
                return Some(cmd);
            }
        }
        None
    }
}
