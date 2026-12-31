//! Priority target bypasses the ordinary defender, but it still cannot
//! target combat units or shoot through a defensible district.
use super::*;
use c6_rules::FormationClass;

pub fn prepare_priority_target(
    state: &crate::state::GameState,
    actor: PlayerId,
    id: UnitId,
    plot: PlotId,
) -> Result<AttackPlan, CombatError> {
    let u = state.units().get(id).ok_or(CombatError::UnknownUnit)?;
    if u.owner != actor {
        return Err(CombatError::NotOwned);
    }
    let d = state.rules().unit(u.kind);
    if !d.flags.bypass_combat || crate::movement::orders::crowded(state, u) {
        return Err(CombatError::CannotAttack);
    }
    let mode = if d.bombard > d.ranged {
        AttackMode::Bombard
    } else {
        AttackMode::Ranged
    };
    prepare_attack_from(state, actor, u, mode, plot, Approach::Priority)
}

pub(super) fn target(state: &crate::state::GameState, u: &Unit, p: PlotId) -> Option<CombatTarget> {
    let r = state.rules();

    if district::target(state, u.owner, p).is_some() {
        return None;
    }
    let actor = state.players().get(u.owner)?;
    let attacker = r.unit(u.kind);
    // The first support or vulnerable embarked unit short-circuits
    // GetBestDefender. A combat unit chosen that way fails the command.
    let chosen = state
        .units_at(p)
        .filter_map(|id| state.units().get(id))
        .find(|other| {
            let d = r.unit(other.kind);
            other.hp > 0
                && d.on_primary_layer()
                && state.is_at_war(u.owner, other.owner)
                && crate::visibility::sees_unit(state, actor, other)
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
        && air::combat_base(state, u)
            >= weapon_strength(state, u, AttackMode::Ranged).max(weapon_strength(
                state,
                u,
                AttackMode::Bombard,
            ))
    {
        return None;
    }
    Some(CombatTarget::Unit(chosen.id))
}
