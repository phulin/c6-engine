//! XP2 locks experience at each threshold until a promotion is chosen.
//! Combat rounds modified awards up. Recon discovery awards truncate.
use crate::modifiers;
use c6_core::UnitId;
use c6_rules::{Channel, CityState, CompiledRules, UnitClass};
use c6_state::{GameState, PlayerKind, Unit, WorldMut};

pub(crate) fn eligible(r: &CompiledRules, u: &Unit) -> bool {
    r.unit(u.kind).earns_experience() && !u.can_promote()
}

pub(crate) fn multiplier_q8(r: &CompiledRules, s: &GameState, u: &Unit, attacking: bool) -> i32 {
    let mut percent = 100 + modifiers::unit_bonus(r, s, u, Channel::ExperiencePercent);
    if attacking && s.has_city_state_bonus(u.owner, CityState::Kabul) {
        percent += 100;
    }
    percent.max(0) * 256 / 100
}

pub(crate) fn change(w: &mut WorldMut<'_>, id: UnitId, xp: u16) {
    if xp > 0
        && w.state().units().get(id).is_some_and(|u| {
            u.hp > 0
                && !u.can_promote()
                && w.state()
                    .players()
                    .get(u.owner)
                    .is_some_and(|p| p.kind != PlayerKind::Barbarian)
        })
    {
        w.edit_unit(id, |u| {
            u.xp = u.xp.saturating_add(xp).min(u.xp_for_next_level())
        });
    }
}

/// AdjustUnitGrantExperience uses a negative amount to fill the next level.
pub(crate) fn promote(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId) {
    if let Some(u) = w.state().units().get(id).filter(|u| eligible(r, u)) {
        change(w, id, u.xp_for_next_level() - u.xp);
    }
}

pub(crate) fn recon(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, amount: u16) {
    let Some(u) = w.state().units().get(id) else {
        return;
    };
    if r.unit(u.kind).promotion_class == UnitClass::Recon {
        let xp = i32::from(amount) * multiplier_q8(r, w.state(), u, false) / 256;
        change(w, id, xp as u16);
    }
}
