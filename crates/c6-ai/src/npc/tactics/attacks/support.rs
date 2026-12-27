//! A lone support unit is a military target in Targets, even though
//! elimination on entry uses movement and costs no attack.
use super::*;

pub(super) fn is_support(v: &PlayerView<'_>, kind: c6_core::UnitKind) -> bool {
    let d = v.rules().unit(kind);
    d.formation == c6_rules::FormationClass::Support && !d.is_combat()
}

pub(super) fn allowed(
    v: &PlayerView<'_>,
    u: &Unit,
    order: Option<&TacticalOrder<'_>>,
    target: PlotId,
) -> bool {
    let def = v.rules().unit(u.kind);
    def.is_combat()
        && def.can_capture_on_entry()
        && !u.movement.is_zero()
        && !matches!(
            order,
            Some(
                EscortCaptive { .. }
                    | Scout { .. }
                    | RaidCity { .. }
                    | FreeCityAssault { .. }
                    | Garrison { .. }
            )
        )
        && (v.player().kind == PlayerKind::CityState
            || !matches!(order,Some(DefendHome{home_plot,..}|Relief{home_plot,..}) if *home_plot==u.plot || v.distance(*home_plot,target)>4))
}

// The source's own plot is omitted from the index. A ranged unit
// already at weapon range qualifies without moving. Other positions
// require the same movement remainder as FindUnitsInStrikingDistance.
pub(super) fn reachable(
    v: &PlayerView<'_>,
    q: &SpatialQueries<'_>,
    plot: PlotId,
    range: u32,
    needs_moves: bool,
) -> bool {
    let can_stop = |p| {
        q.arrival(p)
            .is_some_and(|a| a.can_stop && (!needs_moves || !a.remaining.is_zero()))
    };
    if range == 0 {
        can_stop(plot)
    } else {
        v.plots_within(plot, range)
            .any(|(p, d)| d == range && can_stop(p))
    }
}

pub(super) fn collect(
    v: &PlayerView<'_>,
    targets: &Targets,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    ops: &[NpcOperation],
    shots: &mut Vec<Shot>,
    tier: &mut Priority,
) {
    let role = TacticalOrder::for_unit(v, ops, u.id);
    let def = v.rules().unit(u.kind);
    let guard = v.player().kind == PlayerKind::CityState && matches!(role, Some(DefendHome { .. }))
        || u.tribe
            .and_then(|id| v.own_tribe(id))
            .is_some_and(|t| t.defender == u.id);
    let mut eligible = targets
        .support
        .iter()
        .filter(|e| allowed(v, u, role.as_ref(), e.plot))
        .peekable();
    if *tier < Priority::High || eligible.peek().is_none() {
        return;
    }
    let Some(mut plan) = q.prepare_reach(u.id, 2) else {
        return;
    };
    let bound = plan.bound();
    let range = occupation::weapon_range(v, u);
    let garrison = def.range == 0 && def.bombard == 0 && v.in_defensible_district(u.id);

    // Probe all targets before requesting positions. The latter keep
    // this source's two-turn labels but close public arrival indexing.
    let mut candidates = Vec::new();
    for e in eligible {
        let distance = v.distance(u.plot, e.plot);
        if distance > bound || distance.abs_diff(range) > bound {
            continue;
        }
        let Some(t) = v.visible_threat(e.id) else {
            continue;
        };
        let priority = priority(v, targets, t);
        if priority > *tier || garrison && priority != Priority::High {
            continue;
        }
        let q = plan.reach();
        if distance == range || reachable(v, q, e.plot, range, def.ranged != 0) {
            candidates.push((e, priority, t.barbarian));
        }
    }
    for (e, priority, barbarian) in candidates {
        if priority > *tier {
            continue;
        }
        for pos in q.occupation_positions(u.id, e.plot) {
            if pos.plot != u.plot && (guard || !pos.next_turn && u.has_moved)
                || pos
                    .occupant
                    .is_some_and(|ally| !volley::same_controller(v, ops, u.id, ally))
                || v.player().kind != PlayerKind::CityState
                    && matches!(role,Some(DefendHome{home_plot,..}|Relief{home_plot,..}) if v.distance(home_plot,pos.plot)>4)
            {
                continue;
            }
            if !guard {
                *tier = priority
            }
            shots.push(Shot {
                can_anchor: true,
                mission: role.and_then(|o| o.key()),
                attack_turn: if pos.next_turn { 2 } else { 1 },
                occupant: pos.occupant,
                guard,
                max_hp: Unit::MAX_HP,
                start: u.plot,
                origin: pos.plot,
                unit: u.id,
                hp: u.hp,
                target: CombatTarget::Unit(e.id),
                target_plot: e.plot,
                target_hp: e.hp,
                mode: if def.bombard > 0 {
                    AttackMode::Bombard
                } else if def.ranged > 0 {
                    AttackMode::Ranged
                } else {
                    AttackMode::Melee
                },
                damage: i32::from(e.hp),
                barbarian,
                priority,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_two_turn_index_matches_every_support_ring_and_the_spent_movement_gate() {
        let sim = c6_sim::Simulator::new_stock(Default::default());
        let v = PlayerView::from_simulator(&sim, PlayerId::new(0)).unwrap();
        let (unit, _) = v
            .owned_units()
            .find(|(_, u)| v.rules().unit(u.kind).is_combat())
            .unwrap();
        let mut q = v.spatial_queries();
        let arrivals = q.reach(unit, 2).to_vec();
        assert!(arrivals.iter().any(|a| a.remaining.is_zero()));
        for i in 0..v.plot_count() {
            let plot = PlotId::new(i as u32);
            for range in 0..=3 {
                for needs_moves in [false, true] {
                    let old = arrivals.iter().any(|a| {
                        a.can_stop
                            && v.distance(a.plot, plot) == range
                            && (!needs_moves || !a.remaining.is_zero())
                    });
                    assert_eq!(
                        reachable(&v, &q, plot, range, needs_moves),
                        old,
                        "{plot:?} {range} {needs_moves}"
                    );
                }
            }
        }
    }
}
