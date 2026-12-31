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
        && (def.can_capture_on_entry() || def.range > 0)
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
            || !matches!(order,Some(Relief{home_plot,..}) if *home_plot==u.plot || v.distance(*home_plot,target)>4))
}

pub(super) fn collect(
    v: &PlayerView<'_>,
    targets: &Targets,
    plans: &Plans,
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
    let garrison = def.range == 0 && def.bombard == 0 && v.in_defensible_district(u.id);
    for e in &targets.support {
        if !allowed(v, u, role.as_ref(), e.plot) || !plans.targeted(u.id, e) {
            continue;
        }
        let Some(t) = v.visible_threat(e.id) else {
            continue;
        };
        let Some(priority) = plans.tier(e) else {
            continue;
        };
        let barbarian = t.barbarian;
        if priority > *tier || garrison && priority != Priority::High {
            continue;
        }
        let recruited = plans.recruits(v, u, e);
        for pos in plans
            .entries(u.id)
            .iter()
            .filter(|p| p.target == e.id && p.turn <= 2)
        {
            let Some(occupant) = volley::occupant(v, targets, u, pos.origin) else {
                continue;
            };
            if pos.origin != u.plot && (guard || pos.turn == 1 && u.has_moved)
                || occupant.is_some_and(|ally| !volley::same_controller(v, ops, u.id, ally))
                || v.player().kind != PlayerKind::CityState
                    && matches!(role,Some(Relief{home_plot,..}) if v.distance(home_plot,pos.origin)>4)
            {
                continue;
            }
            if priority != Priority::High
                && def.range == 0
                && v.forecast_return_at(u.id, e.id, pos.origin)
                    .is_some_and(|f| f.defender_damage >= i32::from(u.hp))
            {
                continue;
            }
            if !guard && recruited {
                *tier = priority
            }
            shots.push(Shot {
                attack_turn: pos.turn,
                enter: def.range == 0,
                guard,
                max_hp: Unit::MAX_HP,
                start: u.plot,
                origin: pos.origin,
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
                damage: pos.damage,
                barbarian,
                priority,
            });
        }
    }
}
