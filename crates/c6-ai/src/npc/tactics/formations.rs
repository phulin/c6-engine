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
    visits: Vec<Pair>,
    raid: Option<(Mission, bool)>,
    // The partner is marked processed, but remains on the tactical list
    // for actions such as promotion that do not test that flag.
    processed: Vec<UnitId>,
}

impl Assignments {
    pub(super) fn clear_siege(&mut self) {
        self.visits.clear();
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
        // Only Tactical::ExecuteLeaderFormationMoves marks the partner
        // processed. MakeFormationNode marks movement attempts instead.
        if self.orders.is_some() {
            self.processed.push(target);
        }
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
                    target: PendingActor::for_unit(v, &self.operations, target),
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

// MatchUnitsForFormation uses TurnsTo, which includes the starting
// location and occupied positions. Ties favor fewer remaining moves,
// then the first melee member in team order.
impl Activation {
    // MatchUnitsForFormation sees the result of recruitment before
    // Execute visits the team. ExitFormation removes only its issuer.
    fn single_after_assignment(&self, v: &PlayerView<'_>, u: &Unit) -> bool {
        u.escort.is_none()
            || self.recruit_detach.contains(&u.id)
            || v.formation_members(u.id)
                .into_iter()
                .flatten()
                .all(|id| id == u.id || self.recruit_detach.contains(&id))
    }

    fn partner(&self, v: &PlayerView<'_>, units: &[UnitId], charge: &Unit) -> Option<(u32, Pair)> {
        units
            .iter()
            .filter_map(|&id| {
                let guard = v.own_unit(id)?;
                let d = v.rules().unit(guard.kind);
                if !self.single_after_assignment(v, guard)
                    || d.formation != FormationClass::LandCombat
                    || d.promotion_class == c6_rules::UnitClass::Recon
                    || d.bombard > 0
                    || d.ranged > 0 && d.promotion_class != c6_rules::UnitClass::GiantDeathRobot
                {
                    return None;
                }
                let stop = self.stops(id).iter().find(|a| a.plot == charge.plot)?;
                Some((stop.turn, stop.remaining.q8(), id))
            })
            .min_by_key(|&(turn, moves, _)| (turn, moves))
            .map(|(turn, _, guard)| {
                (
                    turn,
                    Pair {
                        mover: guard,
                        target: charge.id,
                        destination: charge.plot,
                    },
                )
            })
    }

    pub(in crate::npc) fn match_siege(
        &mut self,
        v: &PlayerView<'_>,
        f: &crate::npc::AssaultForce,
    ) -> bool {
        self.match_team(v, &f.units)
    }

    fn match_team(&mut self, v: &PlayerView<'_>, units: &[UnitId]) -> bool {
        let mut ready = true;
        let mut pairs = Vec::new();
        for charge in units.iter().filter_map(|&id| v.own_unit(id)).filter(|u| {
            self.single_after_assignment(v, u)
                && v.rules().unit(u.kind).promotion_class == c6_rules::UnitClass::Support
        }) {
            if let Some((turn, pair)) = self.partner(v, units, charge) {
                ready &= turn == 0;
                pairs.push(pair);
            }
        }
        // DoesUnitNeedFormation returns the first matching pair for
        // *each* unit. Two charges can name the same guard. A failed
        // visit does not consume the other member's turn in the list.
        self.formations.visits.clear();
        if !pairs.is_empty() {
            for (id, _) in v.units_in_slot_order() {
                if let Some(&pair) = pairs.iter().find(|p| id == p.mover || id == p.target) {
                    self.formations.visits.push(if id == pair.mover {
                        pair
                    } else {
                        Pair {
                            mover: id,
                            target: pair.mover,
                            ..pair
                        }
                    });
                }
            }
            self.formations.visits.reverse();
        }
        ready
    }
}

impl MinorSeat {
    pub(in crate::npc) fn raid_formation(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        tribe: c6_core::TribeId,
    ) -> (bool, Option<Command>) {
        let Some(op @ RaidCity { units, .. }) = TacticalOrder::groups(v, &self.operations)
            .find(|op| matches!(op,RaidCity{tribe:id,..} if *id==tribe))
        else {
            return (true, None);
        };
        let key = op.key().unwrap();
        let ready = if let Some((old, ready)) = self.activation.formations.raid
            && old == key
        {
            ready
        } else {
            let ready = self.activation.match_team(v, units);
            self.activation.formations.raid = Some((key, ready));
            ready
        };
        (ready, self.formation_visits(v, q, key))
    }

    pub(super) fn formation_visits(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        key: Mission,
    ) -> Option<Command> {
        while let Some(Pair {
            mover,
            target,
            destination,
        }) = self.activation.formations.visits.pop()
        {
            let (Some(lead), Some(other)) = (v.own_unit(mover), v.own_unit(target)) else {
                continue;
            };
            if lead.escort.is_some()
                || other.escort.is_some()
                || [mover, target].iter().any(|&id| {
                    TacticalOrder::for_unit(v, &self.operations, id).and_then(|o| o.key())
                        != Some(key)
                })
            {
                continue;
            }
            let unit = PendingActor::for_unit(v, &self.operations, mover);
            let partner = PendingActor::for_unit(v, &self.operations, target);
            if lead.plot == destination {
                if other.plot == destination {
                    if let Some(cmd) = self.activation.formations.link(v, mover, target) {
                        return Some(cmd);
                    }
                } else if let Some(cmd) =
                    self.activation
                        .approach_partner(v, partner, unit, destination)
                {
                    return Some(cmd);
                }
                continue;
            }
            // The lead walks without swapping. Even if the destination
            // is occupied, submit the move and call the partner to the
            // actual stop after the simulator has resolved the request.
            self.activation.direct(mover);
            let path = q
                .reach(mover, 2)
                .iter()
                .any(|a| a.can_stop && a.plot == destination)
                .then(|| q.take_path_to(mover, destination))
                .flatten()
                .and_then(|path| movement(v, lead, path));
            if !v.can_queue_move_to(mover, destination) {
                continue;
            }
            self.activation.queue(PendingStep::Meet {
                unit,
                partner,
                from: other.plot,
            });
            return Some(path.unwrap_or(Command::Movement(MovementOrder::MoveTo {
                unit: mover,
                destination,
            })));
        }
        None
    }
}

impl Activation {
    fn swap_partner(
        &mut self,
        unit: PendingActor,
        target: PendingActor,
        to: PlotId,
        second: UnitId,
    ) -> Command {
        self.direct(unit.id);
        self.queue(PendingStep::Escort { unit, target, to });
        Command::Movement(MovementOrder::SwapUnits {
            first: unit.id,
            second,
        })
    }

    pub(super) fn approach_partner(
        &mut self,
        v: &PlayerView<'_>,
        unit: PendingActor,
        target: PendingActor,
        to: PlotId,
    ) -> Option<Command> {
        if let Some(other) = v.swap_partner_at(unit.id, to) {
            return Some(self.swap_partner(unit, target, to, other));
        }
        if !v.can_queue_move_to(unit.id, to) {
            return None;
        }
        self.direct(unit.id);
        self.queue(PendingStep::Escort { unit, target, to });
        Some(Command::Movement(MovementOrder::MoveTo {
            unit: unit.id,
            destination: to,
        }))
    }
}
