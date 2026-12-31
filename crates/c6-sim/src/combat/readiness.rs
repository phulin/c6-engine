//! The unit's action balance survives an intermediate shot even though
//! its formation loses the ability to move. XP2 HasMoved compares that
//! balance with GetMaxMoves on the current tile, including fractional costs.
use super::*;
use crate::movement::{NavView, allowance_in};

/// Validate the plot operation separately from an immediate attack. The
/// operation selects the stronger weapon, preferring ranged on ties.
pub fn plot_order(
    world: crate::World<'_>,
    actor: PlayerId,
    id: UnitId,
    plot: PlotId,
    air: bool,
) -> Result<Option<AttackPlan>, CombatError> {
    let r = world.rules();
    let s = world.state;
    let u = s.units().get(id).ok_or(CombatError::UnknownUnit)?;
    if u.owner != actor {
        return Err(CombatError::NotOwned);
    }
    if (r.unit(u.kind).domain == Domain::Air) != air {
        return Err(CombatError::UnsupportedMode);
    }
    let mode =
        if weapon_strength(s, u, AttackMode::Bombard) > weapon_strength(s, u, AttackMode::Ranged) {
            AttackMode::Bombard
        } else {
            AttackMode::Ranged
        };
    let plan = prepare_attack_from(world, actor, u, mode, plot, Approach::RangeOrder)?;
    Ok((!u.movement.is_zero()).then_some(plan))
}

fn mobile(s: &GameState, u: &Unit) -> bool {
    let r = s.rules();
    r.unit(u.kind).flags.can_attack_after_moving
        || modifiers::has_ability(s, u, c6_rules::RuleFlag::AttackAfterMoving)
}

pub fn can_attack_after_moving(s: &GameState, u: &Unit) -> bool {
    let r = s.rules();
    mobile(s, u)
        || crate::movement::allowance(s, u, u.plot, u.embarked)
            > MovementPoints::from_whole(r.unit(u.kind).base_movement.into())
}

pub(crate) fn check_action(
    r: &CompiledRules,
    u: &Unit,
    mode: AttackMode,
) -> Result<(), CombatError> {
    if u.hp <= 0 || u.attacks_remaining == 0 || u.movement.is_zero() {
        return Err(CombatError::CannotAttack);
    }
    if !r.unit(u.kind).supports_attack_mode(mode) {
        return Err(CombatError::UnsupportedMode);
    }
    Ok(())
}

pub(crate) fn ready_at(s: &GameState, u: &Unit, mode: AttackMode, view: NavView) -> bool {
    let r = s.rules();
    if !matches!(mode, AttackMode::Bombard | AttackMode::Ranged) || mobile(s, u) {
        return true;
    }
    let maximum = allowance_in(s, u, u.plot, u.embarked, view);
    maximum > MovementPoints::from_whole(r.unit(u.kind).base_movement.into())
        || u.movement >= maximum
}

pub(crate) fn check_attack_readiness(
    s: &GameState,
    u: &Unit,
    mode: AttackMode,
) -> Result<(), CombatError> {
    let r = s.rules();
    check_action(r, u, mode)?;
    if !ready_at(s, u, mode, NavView::Actual) {
        return Err(CombatError::CannotAttack);
    }
    Ok(())
}
