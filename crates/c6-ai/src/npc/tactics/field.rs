//! XP2 tactical actions interleaved with attacks by each minor's priority list.
use super::*;
use c6_rules::MilitaryFormation;
use c6_sim::movement::search::MovementPolicy as MovePolicy;
use c6_sim::state::PlayerKind;

impl MinorSeat {
    pub(super) fn shelter(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        let barbarian = v.player().kind == PlayerKind::Barbarian;
        for (unit, u) in v.units_in_slot_order() {
            let d = v.rules().unit(u.kind);
            let order = TacticalOrder::for_unit(v, &self.operations, unit);
            if u.movement.is_zero()
                || !self.activation.available(unit)
                || self.activation.formations.linked(unit)
                || d.domain == Domain::Air
                || (v.player().kind != PlayerKind::Barbarian || d.flags.explorer)
                    && !refuge::tactical(v, u)
                || matches!(
                    order,
                    Some(
                        EscortCaptive { .. }
                            | Scout {
                                report: Some(_),
                                ..
                            }
                            | RaidCity { .. }
                            | FreeCityAssault { .. }
                            | Garrison { .. }
                    )
                )
            {
                continue;
            }
            let flee = if !d.is_combat()
                || u.embarked
                || barbarian && d.domain == Domain::Sea && u.hp < Unit::MAX_HP
            {
                true
            } else if u.hp < Unit::MAX_HP {
                if u.hp * 2 > Unit::MAX_HP || self.activation.battle.plans.has_kill(unit) {
                    continue;
                }
                true
            } else if barbarian {
                continue;
            } else {
                false
            };
            let power = targets.influence.get(q);
            let danger = power[u.plot.index()];
            if danger == 0
                || !flee
                    && i32::from(danger)
                        <= v.observed_weapon(unit, AttackMode::Melee)
                            .max(v.observed_weapon(unit, AttackMode::Ranged))
                            .unwrap_or(0)
                            + 20
            {
                continue;
            }
            if let Some(to) = workers::safest_plot(
                v,
                u,
                self.activation.stops(u.id),
                power,
                &self.activation.sheltered,
            ) {
                self.activation.done.push(unit);
                self.activation.sheltered.push(to);
                if let Some(cmd) = q
                    .ordered(unit, to, MovePolicy::MOVE)
                    .and_then(|p| movement(v, u, p))
                {
                    self.activation.queue(PendingStep::FinishMoves(unit));
                    return Some(cmd);
                }
                if v.can_finish_moves(unit) {
                    return Some(Command::Movement(MovementOrder::FinishMoves { unit }));
                }
            }
        }
        None
    }
}

pub(super) fn reinforcement(v: &PlayerView<'_>, u: &Unit) -> Option<UnitId> {
    v.neighbors(u.plot).into_iter().find_map(|p| {
        v.units_in_slot_order()
            .find(|(_, a)| {
                a.plot == p && a.kind == u.kind && a.formation == MilitaryFormation::Single
            })
            .map(|(id, _)| id)
    })
}

impl MinorSeat {
    /// Tactical healing is decided after field attacks and before chase.
    /// A safe casualty finishes here, even when already fortified.
    pub(super) fn heal(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        targets: &mut Targets,
    ) -> Option<Command> {
        if v.player().kind != PlayerKind::CityState {
            return None;
        }
        for (id, u) in v.units_in_slot_order() {
            if u.hp == Unit::MAX_HP
                || u.embarked
                || !self.activation.available(id)
                || !refuge::tactical(v, u)
                || targets.influence.get(q)[u.plot.index()] != 0
            {
                continue;
            }
            self.activation.done.push(id);
            if v.rules().unit(u.kind).domain == Domain::Sea
                && v.remembered_plot(u.plot).and_then(|p| p.owner()) != Some(v.actor())
            {
                // ExecuteHealMoves requests a return only for INVALID_LOCATION.
                // Both a usable port and a valid alternate process the ship in place.
                if let Some((city, c)) = v
                    .owned_cities()
                    .min_by_key(|(_, c)| v.distance(c.plot, u.plot))
                    && q.alternate_by_city(id, city, 10).is_none()
                    && v.can_queue_move_to(id, c.plot)
                {
                    return Some(Command::Movement(MovementOrder::MoveTo {
                        unit: id,
                        destination: c.plot,
                    }));
                }
                continue;
            }
            if let Some(order) = rest(v, u) {
                return Some(Command::Movement(order));
            }
        }
        None
    }

    /// Chase follows healing but precedes every wander draw. Execute one
    /// order at a time so the next recruit sees the new stacking situation.
    pub(super) fn chase(&mut self, v: &PlayerView<'_>, targets: &mut Targets) -> Option<Command> {
        if targets.enemies.is_empty() || v.player().kind == PlayerKind::FreeCities {
            return None;
        }
        for (id, u) in v.units_in_slot_order() {
            let def = v.rules().unit(u.kind);
            if def.domain != Domain::Land
                || !def.is_combat()
                || u.movement.is_zero()
                || !self.activation.available(id)
                || self.activation.formations.linked(id)
                || !refuge::tactical(v, u)
            {
                continue;
            }
            match TacticalOrder::for_unit(v, &self.operations, id) {
                Some(DefendHome { .. })
                    if !u
                        .tribe
                        .and_then(|t| v.own_tribe(t))
                        .is_some_and(|t| t.defender == u.id) => {}
                None => {}
                _ => continue,
            }
            let Some(to) = chase_destination(v, &self.activation.battle.plans, u, targets) else {
                continue;
            };
            self.activation.done.push(id);
            let order = if to == u.plot {
                v.can_fortify(id)
                    .then_some(MovementOrder::FortifyUnit { unit: id })
            } else {
                v.can_queue_move_to(id, to)
                    .then_some(MovementOrder::AttackMove {
                        unit: id,
                        destination: to,
                    })
            };
            if v.can_finish_moves(id) {
                if order.is_none() {
                    return Some(Command::Movement(MovementOrder::FinishMoves { unit: id }));
                }
                self.activation.queue(PendingStep::FinishMoves(id));
            }
            if let Some(order) = order {
                return Some(Command::Movement(order));
            }
        }
        None
    }
}

fn chase_destination(
    v: &PlayerView<'_>,
    plans: &attacks::Plans,
    u: &Unit,
    targets: &Targets,
) -> Option<PlotId> {
    // FindNearbyTarget overwrites the candidate on every successful two-
    // turn check. Recent sightings follow visible targets in the list.
    let mut best = None;
    for enemy in &targets.enemies {
        let plot = enemy.plot;
        let distance = v.distance(u.plot, plot);
        if !plans.targeted(u.id, enemy) || distance >= 8 || !plans.low_priority(enemy) {
            continue;
        }
        if distance == 0 {
            return Some(u.plot);
        }
        if plans.reaches(u.id, plot, 2) {
            best = Some(plot);
        }
    }
    let goal = best?;
    let range = [AttackMode::Ranged, AttackMode::Bombard]
        .into_iter()
        .find_map(|mode| v.attack_range(u.id, mode))
        .unwrap_or(1)
        .max(1);
    // The planner includes the source as the first turn-one position.
    if v.distance(u.plot, goal) <= range {
        return Some(u.plot);
    }
    plans
        .stops(u.id)
        .iter()
        .find(|a| {
            a.turn == 0 && v.distance(a.plot, goal) <= range && !v.friendly_blocker(u.id, a.plot)
        })
        .map(|a| a.plot)
}

enum Wander {
    Return(PlotId),
    Move(PlotId),
    Hold,
    Fortify,
}

fn wander(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    plans: &attacks::Plans,
    rng: &mut c6_sim::DecisionDraws,
) -> Option<Wander> {
    let (home, area, minor) = match v.player().kind {
        PlayerKind::CityState => (v.owned_cities().next()?.1.plot, None, true),
        PlayerKind::FreeCities => {
            let (id, c) = v.owned_cities().find(|(_, c)| {
                c.identity
                    .independent
                    .as_ref()
                    .is_some_and(|f| f.roster.contains(&u.id))
            })?;
            (c.plot, Some(id), false)
        }
        PlayerKind::Barbarian => {
            let tribe = v.own_tribe(u.tribe?)?;
            let camp = tribe.camp;
            // CreateScouts sets UNITAI_EXPLORE even on ships. Tactical
            // may recruit them, but WanderNearCamp requires role >= 3.
            if camp.is_none() || tribe.explorers.contains(&u.id) {
                return None;
            }
            (camp, v.visible_owning_city(camp), false)
        }
        _ => return None,
    };
    let mut options = plans.patrol(u.id).map(<[_]>::to_vec).unwrap_or_else(|| {
        plans
            .stops(u.id)
            .iter()
            .filter(|a| a.turn == 0 && a.plot != u.plot && v.distance(a.plot, home) <= 5)
            .map(|a| a.plot)
            .collect()
    });
    options.retain(|&p| {
        area.is_none_or(|id| v.npc_local_city_match(id, p)) && v.tactical_stop(u.id, p, false)
    });
    if options.is_empty() {
        let home = if minor {
            let Some(plot) = q.alternate_by_city(u.id, v.owned_cities().next()?.0, 3) else {
                return Some(Wander::Fortify);
            };
            plot
        } else {
            home
        };
        return Some(if u.plot == home {
            Wander::Hold
        } else {
            Wander::Return(home)
        });
    }
    // Both XP2 trees call WeightedVector::ChooseAtRandom, which
    // draws from the item count even for camp influence weights.
    Some(Wander::Move(options[rng.draw_index(options.len())]))
}

impl MinorSeat {
    // Tactical::RecruitUnits precedes AssignMoves. Preserve slot order
    // through attacks, movement interruptions and unit replacement.
    pub(in crate::npc) fn recruit_patrol(&mut self, v: &PlayerView<'_>) {
        if self.activation.patrol.is_some() {
            return;
        }
        let mut roster = v
            .units_in_slot_order()
            .filter_map(|(unit, u)| {
                let d = v.rules().unit(u.kind);
                (self.activation.available(unit)
                    && d.is_combat()
                    && d.domain != Domain::Air
                    && !d.flags.can_improve
                    && refuge::tactical(v, u)
                    && matches!(
                        TacticalOrder::for_unit(v, &self.operations, unit),
                        None | Some(DefendHome { .. })
                    ))
                .then_some(unit)
            })
            .collect::<Vec<_>>();
        roster.reverse();
        self.activation.patrol = Some(roster);
    }

    // PlotWanderNearCity/Camp chooses one destination at a time. Read
    // occupancy again after each mover, including the hex it just vacated.
    pub(super) fn wander_next(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        let mut q = v.spatial_queries(std::mem::take(scratch));
        let cmd = loop {
            let Some(unit) = self.activation.patrol.as_mut().and_then(Vec::pop) else {
                break None;
            };
            let Some(u) = v.own_unit(unit) else { continue };
            if !self.activation.available(unit) || !v.can_finish_moves(unit) {
                continue;
            }
            match TacticalOrder::for_unit(v, &self.operations, unit) {
                None => {}
                Some(DefendHome { .. })
                    if !u
                        .tribe
                        .and_then(|t| v.own_tribe(t))
                        .is_some_and(|t| t.defender == u.id) => {}
                _ => continue,
            }
            let Some(action) = wander(v, &mut q, u, &self.activation.battle.plans, rng) else {
                continue;
            };
            self.activation.done.push(unit);
            let cmd = match action {
                Wander::Return(destination) if v.can_queue_move_to(unit, destination) => {
                    Some(Command::Movement(MovementOrder::ProjectedMove {
                        unit,
                        destination,
                        known_only: false,
                        avoid_land_danger: false,
                        avoid_hostile: false,
                    }))
                }
                Wander::Move(to) if v.can_queue_move_to(unit, to) => {
                    // Only the bid is frozen. Resolve the selected destination
                    // against current blockers and remaining movement.
                    if let Some(path) = q
                        .ordered(unit, to, MovePolicy::MOVE)
                        .filter(|path| path.last().is_some_and(|a| a.turn == 0))
                    {
                        movement(v, u, path)
                    } else {
                        Some(Command::Movement(MovementOrder::MoveTo {
                            unit,
                            destination: to,
                        }))
                    }
                }
                Wander::Fortify if v.can_fortify(unit) => {
                    Some(Command::Movement(MovementOrder::FortifyUnit { unit }))
                }
                _ => None,
            };
            break if let Some(cmd) = cmd {
                self.activation.queue(PendingStep::FinishMoves(unit));
                Some(cmd)
            } else {
                Some(Command::Movement(MovementOrder::FinishMoves { unit }))
            };
        };
        *scratch = q.into_scratch(None);
        cmd
    }
}
