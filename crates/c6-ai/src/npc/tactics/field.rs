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
        for (unit, u) in v.owned_units() {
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
                return Some(cmd);
            }
        }
        None
    }
}

pub(super) fn merge(v: &PlayerView<'_>, u: &Unit, seat: &MinorSeat) -> Option<Command> {
    let primary = u.id;
    for p in v.neighbors(u.plot) {
        if let Some((reinforcement, _)) = v.owned_units().find(|(id, a)| {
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
        for (id, u) in v.owned_units() {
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
        for (id, u) in v.owned_units() {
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
                Some(DefendHome { home_plot, .. }) if home_plot != u.plot => {}
                None => {}
                _ => continue,
            }
            let Some(to) = chase_destination(v, q, u, targets) else {
                continue;
            };
            self.activation.done.push(id);
            if to == u.plot {
                if v.can_fortify(id) {
                    return Some(Command::Movement(MovementOrder::FortifyUnit { unit: id }));
                }
            } else if v.can_queue_move_to(id, to) {
                return Some(Command::Movement(MovementOrder::AttackMove {
                    unit: id,
                    destination: to,
                }));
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

pub(super) fn wander(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    targets: &mut Targets,
    reserved: &[PlotId],
    rng: &mut Rng,
) -> Option<PlotId> {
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
    let formation = v.rules().unit(u.kind).formation;
    let mut options = Vec::new();
    let mut total = 0;
    for a in q.reach(u.id, 1) {
        let p = a.plot;
        if a.turn != 0
            || !a.can_stop
            || p == u.plot
            || reserved.contains(&p)
            || v.distance(p, home) > 5
            || area.is_some_and(|id| v.visible_owning_city(p) != Some(id))
            || targets.enemies.iter().any(|e| e.plot == p)
            || v.owned_units().any(|(_, other)| {
                other.plot == p && v.rules().unit(other.kind).formation == formation
            })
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
            q.alternate_by_city(u.id, v.owned_cities().next()?.0, 3)?
        } else {
            home
        };
        if u.plot == home {
            return None;
        }
        return q
            .route(u.id, home)?
            .iter()
            .rev()
            .find(|a| a.can_stop && a.turn == 0 && !reserved.contains(&a.plot))
            .map(|a| a.plot);
    }
    if minor {
        return Some(options[rng.draw_index(options.len())].0);
    }
    let roll = rng.below(total);
    options
        .into_iter()
        .find(|&(_, hi)| roll < hi)
        .map(|(p, _)| p)
}
