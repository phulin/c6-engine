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
            Some(Scout { .. } | RaidCity { .. } | FreeCityAssault { .. } | Garrison { .. })
        )
        && !matches!(order,Some(DefendHome{home_plot,..}|Relief{home_plot,..}) if *home_plot==u.plot || v.distance(*home_plot,target)>4)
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
    let guard = u
        .tribe
        .and_then(|id| v.own_tribe(id))
        .is_some_and(|t| t.defender == u.id);
    for e in &targets.support {
        if !allowed(v, u, role.as_ref(), e.plot)
            || v.distance(u.plot, e.plot) > q.step_bound(u.id, 2)
        {
            continue;
        }
        let Some(t) = v.visible_threat(e.id) else {
            continue;
        };
        let priority = priority(v, targets, t);
        if priority > *tier
            || priority != Priority::High
                && def.range == 0
                && def.bombard == 0
                && v.in_defensible_district(u.id)
            || !occupation::in_range(v, q, u, e.plot, false)
        {
            continue;
        }
        for pos in q.occupation_positions(u.id, e.plot) {
            if pos.plot != u.plot && (guard || !pos.next_turn && u.has_moved)
                || pos
                    .occupant
                    .is_some_and(|ally| !volley::same_controller(v, ops, u.id, ally))
                || matches!(role,Some(DefendHome{home_plot,..}|Relief{home_plot,..}) if v.distance(home_plot,pos.plot)>4)
            {
                continue;
            }
            if !guard {
                *tier = priority
            }
            shots.push(Shot {
                mission: role.and_then(|o| o.key()),
                next_turn: pos.next_turn,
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
                barbarian: t.barbarian,
                priority,
            });
        }
    }
}
