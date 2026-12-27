//! XP2 tactical actions interleaved with attacks by each minor's priority list.
use super::*;
use c6_rules::{Channel, FormationClass, MilitaryFormation, ModifierOp};
use c6_state::PlayerKind;
use std::cmp::Reverse;

impl MinorSeat {
    pub(super) fn support(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        for (charge, u) in v.owned_units() {
            let d = v.rules().unit(u.kind);
            if d.formation != FormationClass::Support
                || d.build_charges
                || u.escort.is_some()
                || !self.activation.available(charge)
            {
                continue;
            }
            let reach = q.reach(charge, 2);
            let Some((guard, other)) = v
                .owned_units()
                .filter(|(_, a)| {
                    let def = v.rules().unit(a.kind);
                    def.domain == d.domain && def.is_combat() && a.escort.is_none()
                })
                .min_by_key(|(_, a)| {
                    if a.plot == u.plot
                        || reach.iter().any(|pos| pos.plot == a.plot && pos.can_stop)
                    {
                        (0, -i64::from(v.rules().unit(a.kind).melee))
                    } else {
                        (1, i64::from(v.distance(u.plot, a.plot)))
                    }
                })
            else {
                continue;
            };
            if v.can_escort(guard, charge) {
                self.activation.done.push(charge);
                return Some(Command::Movement(MovementOrder::Escort { guard, charge }));
            }
            if !u.movement.is_zero()
                && other.plot != u.plot
                && let Some(path) = q.route(charge, other.plot)
                && let Some(cmd) = movement(v, u, path)
            {
                if !path.iter().any(|a| a.turn == 0 && a.plot == other.plot) {
                    self.activation.done.push(charge)
                }
                return Some(cmd);
            }
        }
        None
    }

    pub(super) fn promotion(&self, v: &PlayerView<'_>, u: &Unit) -> Option<c6_core::PromotionKind> {
        let d = v.rules().unit(u.kind);
        v.iter_legal_promotions(u.id).min_by_key(|&k| {
            let p = v.rules().promotion(k);
            let cost = v.game_speed().adjust(
                d.cost + d.cost_progression * i32::from(v.player().unit_built_count(u.kind)),
            );
            // Promotion healing has the same value for every candidate.
            let mut value = 0;
            for m in &p.modifiers {
                let ModifierOp::Add(n) = m.op else { continue };
                value += match m.channel {
                    Channel::MovementAllowance => (0.33f32 * n as f32 * cost as f32) as i32,
                    Channel::SightRange if d.sight > 0 => {
                        (0.25f32 * n as f32 * cost as f32 / f32::from(d.sight)) as i32
                    }
                    Channel::CombatStrength if d.melee > 0 => {
                        let mut counts = Vec::<(c6_core::UnitKind, i32)>::new();
                        for s in self.observations.iter().filter(|s| {
                            s.side == PlayerKind::Major
                                && v.is_at_war(s.owner)
                                && v.rules().unit(s.kind).is_combat()
                        }) {
                            if let Some((_, count)) = counts.iter_mut().find(|c| c.0 == s.kind) {
                                *count += 1
                            } else {
                                counts.push((s.kind, 1))
                            }
                        }
                        counts
                            .into_iter()
                            .filter_map(|(kind, count)| {
                                let enemy = v.rules().unit(kind).melee;
                                (enemy > 0).then(|| {
                                    ((f32::from(d.melee - enemy) + 0.04 * n as f32) * count as f32)
                                        as i32
                                })
                            })
                            .max()
                            .unwrap_or(0)
                            .clamp(0, 10)
                    }
                    _ => 0,
                }
            }
            Reverse(value.max(5 * i32::from(p.tier)))
        })
    }

    pub(super) fn shelter(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        let barbarian = v.player().kind == PlayerKind::Barbarian;
        let mut computed = false;
        for (unit, u) in v.owned_units() {
            let d = v.rules().unit(u.kind);
            if u.movement.is_zero()
                || !self.activation.available(unit)
                || d.domain == Domain::Air
                || v.player().kind == PlayerKind::CityState && !refuge::tactical(v, u)
                || matches!(
                    TacticalOrder::for_unit(v, &self.operations, unit),
                    Some(Scout { .. } | RaidCity { .. } | FreeCityAssault { .. } | Garrison { .. })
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
            if !computed {
                q.observed_influence_into(&mut targets.influence);
                computed = true
            }
            let danger = targets.influence[u.plot.index()];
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
            if let Some(to) =
                workers::safest_plot(v, u, q, &targets.influence, &self.activation.sheltered)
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

pub(super) fn merge(v: &PlayerView<'_>, u: &Unit) -> Option<Command> {
    let primary = u.id;
    for p in v.neighbors(u.plot) {
        if let Some((reinforcement, _)) = v.owned_units().find(|(id, a)| {
            a.plot == p
                && a.kind == u.kind
                && a.formation == MilitaryFormation::Single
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

pub(super) fn chase(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    targets: &Targets,
    reserved: &[PlotId],
) -> Option<PlotId> {
    let d = v.rules().unit(u.kind);
    if d.domain != Domain::Land || v.player().kind == PlayerKind::FreeCities {
        return None;
    }
    let mode = if d.ranged > 0 {
        AttackMode::Ranged
    } else if d.bombard > 0 {
        AttackMode::Bombard
    } else {
        AttackMode::Melee
    };
    let t = targets.enemies.iter().rev().find(|e| {
        v.distance(u.plot, e.plot) < 8
            && attacks::low_priority(v, targets, e.id)
            && !q.attack_origins(u.id, mode, e.plot, 2).is_empty()
    })?;
    let range = v.attack_range(u.id, mode).unwrap_or(1).max(1);
    if v.player().kind == PlayerKind::CityState && v.distance(u.plot, t.plot) <= range {
        return Some(u.plot);
    }
    q.reach(u.id, 1)
        .iter()
        .find(|a| {
            a.can_stop
                && a.turn == 0
                && !reserved.contains(&a.plot)
                && v.distance(a.plot, t.plot) <= range
        })
        .map(|a| a.plot)
}

pub(super) fn wander(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    targets: &Targets,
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
        if !minor {
            weight += u32::from(targets.influence[p.index()] == 0);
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
