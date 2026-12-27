//! XP2 tactical actions interleaved with attacks by each minor's priority list.
use super::*;
use c6_rules::MilitaryFormation;
use c6_state::PlayerKind;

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
            if u.movement.is_zero()
                || !self.activation.available(unit)
                || self.activation.formations.linked(unit)
                || d.domain == Domain::Air
                || v.player().kind == PlayerKind::CityState && !refuge::tactical(v, u)
                || matches!(
                    TacticalOrder::for_unit(v, &self.operations, unit),
                    Some(
                        EscortCaptive { .. }
                            | Scout { .. }
                            | RaidCity { .. }
                            | FreeCityAssault { .. }
                            | Garrison { .. }
                    )
                )
                || barbarian && v.own_camps().any(|p| p == u.plot)
            {
                continue;
            }
            let flee = if !d.is_combat()
                || u.embarked
                || barbarian && d.domain == Domain::Sea && u.hp < Unit::MAX_HP
            {
                true
            } else if u.hp < Unit::MAX_HP {
                if u.hp * 2 > Unit::MAX_HP
                    || v.iter_attacks_matching(unit, |_| true)
                        .any(|a| a.forecast.defender_damage > i32::from(a.target_hp))
                {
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
            if let Some(to) = workers::safest_plot(v, u, q, power, &self.activation.sheltered)
                && let Some(path) = q.take_path_to(unit, to)
                && let Some(cmd) = movement(v, u, path)
            {
                self.activation.done.push(unit);
                self.activation.sheltered.push(to);
                self.activation.queue(PendingStep::FinishMoves {
                    unit: PendingActor::for_unit(v, &self.operations, unit),
                });
                return Some(cmd);
            }
        }
        None
    }
}

pub(super) fn merge(v: &PlayerView<'_>, u: &Unit, seat: &MinorSeat) -> Option<Command> {
    let primary = u.id;
    for p in v.neighbors(u.plot) {
        if let Some((reinforcement, _)) = v.units_in_slot_order().find(|(id, a)| {
            a.plot == p
                && a.kind == u.kind
                && a.formation == MilitaryFormation::Single
                && !seat.defense_reserved(v, *id)
                && seat.activation.available(*id)
                && v.can_merge_units(primary, *id)
        }) {
            return Some(Command::Unit(UnitOrder::MergeUnits {
                primary,
                reinforcement,
            }));
        }
    }
    None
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
                || u.movement.is_zero()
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
    pub(super) fn chase(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        targets: &mut Targets,
    ) -> Option<Command> {
        if targets.enemies.is_empty() || v.player().kind == PlayerKind::FreeCities {
            return None;
        }
        let minor = v.player().kind == PlayerKind::CityState;
        for (id, u) in v.units_in_slot_order() {
            let def = v.rules().unit(u.kind);
            if def.domain != Domain::Land
                || !def.is_combat()
                || u.movement.is_zero()
                || !self.activation.available(id)
                || self.activation.formations.linked(id)
                || minor && !refuge::tactical(v, u)
            {
                continue;
            }
            match TacticalOrder::for_unit(v, &self.operations, id) {
                Some(DefendHome { home_plot, .. })
                    if v.player().kind == PlayerKind::CityState || home_plot != u.plot => {}
                None => {}
                _ => continue,
            }
            let Some(to) = chase_destination(v, q, u, targets) else {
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
            if minor && v.can_finish_moves(id) {
                if order.is_none() {
                    return Some(Command::Movement(MovementOrder::FinishMoves { unit: id }));
                }
                self.activation.queue(PendingStep::FinishMoves {
                    unit: PendingActor::for_unit(v, &self.operations, id),
                });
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
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    targets: &Targets,
) -> Option<PlotId> {
    // FindNearbyTarget overwrites the candidate on every successful two-
    // turn check. Targets are built in map order, independent of unit IDs.
    let mut best = None;
    let mut bound = None;
    for enemy in &targets.enemies {
        let plot = enemy.plot;
        let distance = v.distance(u.plot, plot);
        if distance >= 8
            || best.is_some_and(|old: PlotId| old.index() >= plot.index())
            || !attacks::low_priority(v, targets, enemy.id)
        {
            continue;
        }
        if distance == 0 {
            return Some(u.plot);
        }
        if distance <= *bound.get_or_insert_with(|| q.step_bound(u.id, 2))
            && q.attack_route(u.id, plot)
                .and_then(|path| path.last())
                .is_some_and(|a| a.plot == plot && a.turn < 2)
        {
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
    q.reach(u.id, 1)
        .iter()
        .find(|a| a.can_stop && a.turn == 0 && v.distance(a.plot, goal) <= range)
        .map(|a| a.plot)
}

enum Wander {
    Move(PlotId),
    Hold,
    Fortify,
}

fn wander(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    targets: &mut Targets,
    rng: &mut Rng,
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
            let camp = v.own_tribe(u.tribe?)?.camp;
            if camp.is_none() {
                return None;
            }
            (camp, v.visible_owning_city(camp), false)
        }
        _ => return None,
    };
    let danger = (!minor).then(|| targets.influence.get(q));
    let mut options = Vec::new();
    let mut total = 0;
    for a in q.reach(u.id, 1) {
        let p = a.plot;
        if a.turn != 0
            || !a.can_stop
            || p == u.plot
            || v.distance(p, home) > 5
            || area.is_some_and(|id| v.visible_owning_city(p) != Some(id))
            || !v.tactical_stop(u.id, p, false)
        {
            continue;
        }
        // Wander Near City uses ChooseAtRandom, not a weighted draw.
        let mut weight = 1;
        if let Some(danger) = danger {
            weight += u32::from(danger[p.index()] == 0);
            if !v.is_discovered(p) {
                weight *= 2;
            }
        }
        total += weight;
        options.push((p, total));
    }
    if total == 0 {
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
            Wander::Move(home)
        });
    }
    let to = if minor {
        options[rng.draw_index(options.len())].0
    } else {
        let roll = rng.below(total);
        options.into_iter().find(|&(_, hi)| roll < hi)?.0
    };
    Some(Wander::Move(to))
}

impl MinorSeat {
    // PlotWanderNearCity/Camp chooses one destination at a time. Read
    // occupancy again after each mover, including the hex it just vacated.
    pub(super) fn wander_next(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut Rng,
        scratch: &mut SpatialScratch,
        targets: &mut Targets,
    ) -> Option<Command> {
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        let cmd = v.units_in_slot_order().find_map(|(unit, u)| {
            let d = v.rules().unit(u.kind);
            if !self.activation.available(unit)
                || !v.can_finish_moves(unit)
                || !d.is_combat()
                || d.domain == Domain::Air
                || d.flags.can_improve
                || v.player().kind == PlayerKind::CityState && !refuge::tactical(v, u)
            {
                return None;
            }
            match TacticalOrder::for_unit(v, &self.operations, unit) {
                None => {}
                Some(DefendHome { home_plot, .. })
                    if v.player().kind == PlayerKind::CityState || home_plot != u.plot => {}
                _ => return None,
            }
            let action = wander(v, &mut q, u, targets, rng)?;
            self.activation.done.push(unit);
            let cmd = match action {
                Wander::Move(to) if v.can_queue_move_to(unit, to) => {
                    // Use the planner's first-turn path. A fallback beyond
                    // reach instead queues the return to the camp or city.
                    if let Some(path) = q.take_path_to(unit, to) {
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
            if let Some(cmd) = cmd {
                self.activation.queue(PendingStep::FinishMoves {
                    unit: PendingActor::for_unit(v, &self.operations, unit),
                });
                Some(cmd)
            } else {
                Some(Command::Movement(MovementOrder::FinishMoves { unit }))
            }
        });
        *scratch = q.into_scratch(None);
        cmd
    }
}
