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
    raid: Option<(Mission, bool)>,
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
    fn partner(&self, v: &PlayerView<'_>, units: &[UnitId], charge: &Unit) -> Option<(u32, Pair)> {
        units
            .iter()
            .filter_map(|&id| {
                let guard = v.own_unit(id)?;
                let d = v.rules().unit(guard.kind);
                if guard.escort.is_some()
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
        let mut ready = true;
        for charge in f.units.iter().filter_map(|&id| v.own_unit(id)).filter(|u| {
            u.escort.is_none()
                && v.rules().unit(u.kind).promotion_class == c6_rules::UnitClass::Support
        }) {
            if let Some((turn, pair)) = self.partner(v, &f.units, charge) {
                ready &= turn == 0;
                self.formations.siege.push((f.proposal.target, pair));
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
    // Each of the three Barbarian City Attack formation nodes updates
    // once before its orders. A two-turn match keeps that child running
    // even when the army already satisfies the rally radius.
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
        if let Some((old, ready)) = self.activation.formations.raid
            && old == key
        {
            return (ready, None);
        }
        let pair = units
            .iter()
            .filter_map(|&id| v.own_unit(id))
            .find(|u| u.escort.is_none() && v.rules().unit(u.kind).flags.ram)
            .and_then(|charge| self.activation.partner(v, units, charge));
        let ready = pair.is_none_or(|(turn, _)| turn == 0);
        self.activation.formations.raid = Some((key, ready));
        (ready, pair.and_then(|(_, p)| self.meet(v, q, p)))
    }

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
            if let Some(cmd) = self.meet(
                v,
                q,
                Pair {
                    mover,
                    target,
                    destination,
                },
            ) {
                return Some(cmd);
            }
        }
        None
    }

    fn meet(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        pair: Pair,
    ) -> Option<Command> {
        let Pair {
            mover,
            target,
            destination,
        } = pair;
        let guard = v.own_unit(mover).filter(|u| u.escort.is_none())?;
        if guard.plot == destination {
            return self.activation.formations.link(v, mover, target);
        }
        if !self.activation.available(mover) || !self.activation.available(target) {
            return None;
        }
        let unit = PendingActor::for_unit(v, &self.operations, mover);
        let partner = PendingActor::for_unit(v, &self.operations, target);
        // MakeFormationNode visits the pair in controller order. If the
        // charge acts first the guard is the partner, so it tries SwapUnits
        // before MoveTo. A blocked lead guard instead calls the charge over.
        let charge_first = v
            .player()
            .units_in_slot_order()
            .find(|&id| id == target || id == mover)
            == Some(target);
        if charge_first && let Some(other) = v.swap_partner_at(mover, destination) {
            return Some(
                self.activation
                    .swap_partner(unit, partner, destination, other),
            );
        }
        if !q
            .reach(mover, 2)
            .iter()
            .any(|a| a.can_stop && a.plot == destination)
        {
            return if charge_first {
                None
            } else {
                self.activation
                    .approach_partner(v, partner, unit, guard.plot)
            };
        }
        let cmd = movement(v, guard, q.take_path_to(mover, destination)?)?;
        self.activation.done.push(mover);
        if let Some(to) = PendingStep::destination(&cmd) {
            self.activation.queue(if to == destination {
                PendingStep::Escort {
                    unit,
                    to,
                    target: partner,
                }
            } else {
                PendingStep::Meet {
                    unit,
                    to,
                    partner,
                    from: destination,
                }
            });
        }
        Some(cmd)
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
        self.done.push(unit.id);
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
        self.done.push(unit.id);
        self.queue(PendingStep::Escort { unit, target, to });
        Some(Command::Movement(MovementOrder::MoveTo {
            unit: unit.id,
            destination: to,
        }))
    }
}
