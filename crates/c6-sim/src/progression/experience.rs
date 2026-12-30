//! XP2 locks experience at each threshold until a promotion is chosen.
//! Combat rounds modified awards up. Recon discovery awards truncate.
use crate::WorldMut;
use crate::modifiers;
use crate::state::{GameState, PlayerKind, Unit};
use c6_core::UnitId;
use c6_rules::{Channel, CityState, CompiledRules, ModifierOp, TargetKind, UnitClass};

pub(crate) fn eligible(r: &CompiledRules, u: &Unit) -> bool {
    r.unit(u.kind).earns_experience() && !u.can_promote()
}

pub(crate) fn multiplier_q8(r: &CompiledRules, s: &GameState, u: &Unit, attacking: bool) -> i32 {
    // ChangeGeneralExperienceModifier converts each application to Q8
    // separately. Training and commander grants are multiples of 25%,
    // leaving only the upgrade carry with a fractional Q8 remainder.
    let q8 = |n: i32| (n * 256).div_euclid(100);
    let grants = s.unit_grants(u.id);
    let ctx = modifiers::EvalContext::for_unit(u.owner, u.id, u.plot);
    let mut multiplier = 256 + q8(grants.experience_percent) + q8(grants.training.xp_bonus());
    for entry in modifiers::Evaluation::new(r, s, &ctx)
        .matching(TargetKind::Unit, Channel::ExperiencePercent)
    {
        multiplier += match entry.def.op {
            ModifierOp::AddPercent(n) => q8(n),
            ModifierOp::HandicapScale { base, origin, step } => s
                .players()
                .get(u.owner)
                .and_then(|p| p.difficulty())
                .map_or(0, |d| q8(base + step * (d as i32 - origin as i32))),
            _ => 0,
        };
    }
    if attacking && s.has_city_state_bonus(u.owner, CityState::Kabul) {
        multiplier += 256;
    }
    multiplier.max(0)
}

pub(crate) fn change(w: &mut WorldMut<'_>, id: UnitId, xp: u16) {
    if let Some(u) = w.state().units().get(id) {
        let credit = credited(w.state(), u, xp);
        if credit > 0 {
            w.edit_unit(id, |u| u.xp += credit);
        }
    }
}

pub(crate) fn credited(s: &GameState, u: &Unit, xp: u16) -> u16 {
    if xp == 0
        || u.hp <= 0
        || s.players()
            .get(u.owner)
            .is_none_or(|p| p.kind == PlayerKind::Barbarian)
    {
        return 0;
    }
    xp.min(u.xp_for_next_level().saturating_sub(u.xp))
}

/// AdjustUnitGrantExperience uses a negative amount to fill the next level.
pub(crate) fn promote(w: &mut WorldMut<'_>, id: UnitId) {
    let r = w.rules();
    if let Some(u) = w.state().units().get(id).filter(|u| eligible(r, u)) {
        change(w, id, u.xp_for_next_level() - u.xp);
    }
}

pub(crate) fn recon(w: &mut WorldMut<'_>, id: UnitId, amount: u16) {
    let r = w.rules();
    let Some(u) = w.state().units().get(id) else {
        return;
    };
    if r.unit(u.kind).promotion_class == UnitClass::Recon {
        let xp = i32::from(amount) * multiplier_q8(r, w.state(), u, false) / 256;
        change(w, id, xp as u16);
    }
}
