//! Priority target bypasses the ordinary defender, but it still cannot
//! target combat units or shoot through a defensible district.
use super::*;
use c6_rules::FormationClass;

pub fn prepare_priority_target(
    world: crate::World<'_>,
    actor: PlayerId,
    id: UnitId,
    plot: PlotId,
) -> Result<AttackPlan, CombatError> {
    let u = world
        .state
        .units()
        .get(id)
        .ok_or(CombatError::UnknownUnit)?;
    if u.owner != actor {
        return Err(CombatError::NotOwned);
    }
    let d = world.rules().unit(u.kind);
    if !d.flags.bypass_combat || crate::movement::orders::crowded(world, u) {
        return Err(CombatError::CannotAttack);
    }
    let mode = if d.bombard > d.ranged {
        AttackMode::Bombard
    } else {
        AttackMode::Ranged
    };
    prepare_attack_from(world, actor, u, mode, plot, Approach::Priority)
}

pub(super) fn target(world: crate::World<'_>, u: &Unit, p: PlotId) -> Option<CombatTarget> {
    let r = world.rules();
    let s = world.state;
    if district::target(r, s, u.owner, p).is_some() {
        return None;
    }
    let actor = s.players().get(u.owner)?;
    let attacker = r.unit(u.kind);
    // The first support or vulnerable embarked unit short-circuits
    // GetBestDefender. A combat unit chosen that way fails the command.
    let chosen = world
        .state
        .units_at(p)
        .filter_map(|id| s.units().get(id))
        .find(|other| {
            let d = r.unit(other.kind);
            other.hp > 0
                && d.on_primary_layer()
                && s.is_at_war(u.owner, other.owner)
                && crate::visibility::sees_unit(r, s, actor, other)
                && (d.formation == FormationClass::Support
                    || other.embarked && !d.flags.fights_embarked)
        })?;
    let d = r.unit(chosen.kind);
    if d.is_combat() || (attacker.domain == Domain::Air && d.formation == FormationClass::Civilian)
    {
        return None;
    }
    // CanAttackTarget first classifies the attacking unit. A corps
    // keeps the same melee/ranged difference as an individual.
    if attacker.domain != Domain::Air
        && air::combat_base(r, s, u)
            >= weapon_strength(r, s, u, AttackMode::Ranged).max(weapon_strength(
                r,
                s,
                u,
                AttackMode::Bombard,
            ))
    {
        return None;
    }
    Some(CombatTarget::Unit(chosen.id))
}
