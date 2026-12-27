//! OperationTeam's contact radius and Operation Attack Units' target
//! radius are separate tests. Only the latter uses remaining movement.
use super::*;

pub(super) fn horizon(v: &PlayerView<'_>, u: &Unit) -> u32 {
    2 * v.base_moves(u.id).expect("own operation member")
}

fn in_area(v: &PlayerView<'_>, targets: &Targets, u: &Unit) -> bool {
    let radius = horizon(v, u);
    if targets.enemies.iter().any(|e| {
        if v.distance(u.plot, e.plot) > radius {
            return false;
        }
        let d = v.rules().unit(e.kind);
        d.on_primary_layer()
            && if d.is_combat() {
                v.visible_target(AttackMode::Melee, e.plot) == Some(CombatTarget::Unit(e.id))
            } else {
                targets.single_primary_target(v, e)
            }
    }) {
        return true;
    }
    v.plots_within(u.plot, radius).any(|(p, _)| {
        if !v.is_visible(p) {
            return false;
        }
        let Some(m) = v.remembered_plot(p) else {
            return false;
        };
        if m.district_kind.is_none() || !m.owner().is_some_and(|owner| v.is_at_war(owner)) {
            return false;
        }
        let d = v.rules().district(m.district_kind);
        d.defensible && m.navigation & c6_state::RememberedPlot::NO_GARRISON == 0
            || d.specialty && m.navigation & c6_state::RememberedPlot::DISTRICT_ACTIVE != 0
    })
}

/// The XP2 Raid City, Barbarian City Attack and Free Cities Assault rows
/// all set Nearby. It takes precedence even when Along March is also set.
pub(super) fn nearby(
    v: &PlayerView<'_>,
    targets: &Targets,
    order: &TacticalOrder<'_>,
    units: &[UnitId],
    target: PlotId,
) -> bool {
    let members = || units.iter().filter_map(|&id| v.own_unit(id));
    let mut nearby = false;
    for member in members() {
        if !attacks::assault_fighter(v, member) {
            continue;
        }
        let distance = v.distance(member.plot, target);
        if distance <= (member.movement.q8() / 256).max(2) {
            // This target itself activates the team in the ordinary case.
            if distance <= horizon(v, member) {
                return true;
            }
            nearby = true;
        }
    }
    if !nearby {
        return false;
    }
    // Extra movement can extend the attack test beyond the team's
    // observation radius. New recruits bypass that gate for one turn.
    let new = match order {
        RaidCity { tribe, .. } => v
            .own_tribe(*tribe)
            .is_some_and(|t| t.last_recruit == Some(v.turn())),
        FreeCityAssault { recruited, .. } => *recruited,
        _ => false,
    };
    new || members().any(|member| in_area(v, targets, member))
}
