//! Directional combat accounting. Scores are separate from diplomatic
//! grievances, war weariness and the unit that receives kill rewards.
use super::*;
use c6_core::BitMask64;

/// Player::Stats runs before production. Each fraction truncates separately
/// in Q8, then AsInt drops the fractional part of each aggregate.
pub(crate) fn snapshot(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    let s = w.state();
    let p = s.players().get(actor).unwrap();
    let mut domains = [0; 3];
    let mut count = |unit: &Unit| {
        let power = weapon_strength(r, s, unit, AttackMode::Melee).max(weapon_strength(
            r,
            s,
            unit,
            AttackMode::Ranged,
        ));
        let weighted = power * i32::from(unit.hp) * 256 / i32::from(Unit::MAX_HP);
        domains[r.unit(unit.kind).domain as usize] += weighted;
    };
    for unit in p.units.iter().filter_map(|&id| s.units().get(id)) {
        count(unit);
    }
    // CalculateMilitaryStrength iterates slots without the IsDelayedDeath
    // exclusion used by maintenance. Reuse the normal weapon evaluation.
    for (kind, hp, formation, embarked) in p.delayed_forces() {
        let mut unit = crate::world::fresh_unit(r, s, actor, kind, c6_core::PlotId::NONE, None);
        unit.hp = hp;
        unit.formation = formation;
        unit.embarked = embarked;
        count(&unit);
    }
    // Stats adds treasury/12 before truncating total power, then subtracts
    // the separately truncated treasury share for GetMilitaryStrength(false).
    let gold = (p.gold_precise() / crate::state::income::TICK / 12) as i32;
    let total = (domains.iter().sum::<i32>() + gold) >> 8;
    let net = total - (gold >> 8);
    let land = domains[Domain::Land as usize] >> 8;
    let sea = domains[Domain::Sea as usize] >> 8;
    let air = domains[Domain::Air as usize] >> 8;
    if p.land_military_strength != land
        || p.military_strength_without_gold != net
        || p.military_strength != total
        || p.air_military_strength != air
        || p.naval_military_strength != sea
    {
        let mut player = w.player_mut(actor).unwrap();
        player.set_military_strength(total);
        player.set_air_military_strength(air);
        player.set_naval_military_strength(sea);
        player.set_land_military_strength(land);
        player.set_military_strength_without_gold(net);
    }
}

/// Only construction and upgrade update the peak. Use the initialized
/// instance, including embarkation, formation and intrinsic unit abilities.
pub(crate) fn trained(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId) {
    let s = w.state();
    let Some(u) = s.units().get(id) else { return };
    if !r.unit(u.kind).can_form_military_formation() {
        return;
    }
    let melee = weapon_strength(r, s, u, AttackMode::Melee) as i16;
    let ranged = weapon_strength(r, s, u, AttackMode::Ranged) as i16;
    let bombard = weapon_strength(r, s, u, AttackMode::Bombard) as i16;
    let mut p = w.player_mut(u.owner).unwrap();
    if bombard > p.highest_bombard_strength {
        p.set_highest_bombard_strength(bombard);
    }
    if melee > p.highest_melee_strength {
        p.set_highest_melee_strength(melee);
    }
    if ranged > p.highest_ranged_strength {
        p.set_highest_ranged_strength(ranged);
    }
}

/// Targets::UnitKilled checks the attacker first, then the primary defender.
/// Interceptors, collateral losses, pillage and civilian conversions have no
/// independent scoring signal. Unit.level counts promotions from zero.
pub(super) fn loss(r: &CompiledRules, w: &mut WorldMut<'_>, loser: UnitId, winner: PlayerId) {
    let u = w.state().units().get(loser).unwrap();
    let owner = u.owner;
    let cost = r.unit(u.kind).cost;
    let score = ((cost >> 2) + (cost >> 4) * i32::from(u.level)) * 256;
    w.change_war_score_q8(winner, owner, score);
    w.change_war_score_q8(owner, winner, -score);
}

pub(crate) fn survey(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    for i in 0..w.state().players().slot_count() {
        let other = PlayerId::from_index(i);
        let s = w.state();
        // A theological death can precede the first declaration. The
        // opponent slot has no decay clock until StartWar initializes it.
        let relation = s.diplomacy().get(actor, other);
        let score = relation.war_score_q8;
        if relation.war_initialized && score != 0 && !s.is_at_war(actor, other) {
            let step = if score.abs() > 1000 * 256 { 100 } else { 10 };
            w.change_war_score_q8(actor, other, -score.clamp(-step * 256, step * 256));
        }
    }
    let s = w.state();
    let p = s.players().get(actor).unwrap();
    let mut batch = modifiers::YieldBatch::new(r, s);
    let mut reports = Vec::new();
    for (id, c) in s.cities().iter() {
        let mut wonders = BitMask64::EMPTY;
        for &plot in &c.territory {
            if p.visible.contains(plot.index())
                && let Some(k) = s
                    .board()
                    .wonder(plot)
                    .or_else(|| s.board().wonder_site(plot).map(|site| site.kind))
            {
                wonders.insert(k.index());
            }
        }
        // Targets refreshes revealed districts even in fog, but only
        // currently visible wonder sites. These inputs stay private.
        if !wonders.is_empty()
            || c.districts.iter().any(|&d| {
                s.districts()
                    .get(d)
                    .is_some_and(|d| p.discovered.contains(d.plot.index()))
            })
        {
            reports.push((id, city_base(&mut batch, s, id), wonders));
        }
    }
    for (id, base, wonders) in reports {
        w.observe_war_city(actor, id, base, wonders, true);
    }
}

pub(crate) fn revealed(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    district: c6_core::DistrictId,
) {
    let s = w.state();
    let Some(city) = s.districts().get(district).map(|d| d.city) else {
        return;
    };
    let base = city_base(&mut modifiers::YieldBatch::new(r, s), s, city);
    w.observe_war_city(actor, city, base, BitMask64::EMPTY, false);
}

/// Stock CityValue with a null evaluating player uses only the default
/// Yields and PseudoYields weights. Each GetExpectedYield is a whole number.
fn city_base(batch: &mut modifiers::YieldBatch<'_>, s: &GameState, id: CityId) -> i32 {
    let c = s.cities().get(id).unwrap();
    let capital = if c.is_original_capital {
        200
    } else if s.players().get(c.owner).unwrap().capital == id {
        100
    } else {
        0
    };
    let y = crate::economy::opening_yields(batch, id);
    let yields = [y.production_q8, y.income.science, y.income.culture].map(|n| (n >> 8) as i32);
    450 + capital + 50 * (i32::from(c.population) / 5) + 7 * yields.into_iter().sum::<i32>()
}
