//! Combat awards use unmodified weapon strengths and round twice. Joint war
//! partners receive the award before the recipient's promotion cap.
use super::*;
use crate::progression::experience::multiplier_q8;
use crate::state::PlayerKind;
use c6_rules::{CityState, GreatPersonClass};

pub(super) use crate::progression::experience::{change, eligible};

pub(super) fn modified(s: &GameState, u: &Unit, raw: i32, attacking: bool) -> u16 {
    let multiplier = multiplier_q8(s, u, attacking);
    ((raw * multiplier + 255) / 256) as u16
}

/// Intrinsic weapon rating, including formation but excluding contextual
/// bonuses and wounds. Used for XP awards and operation threat estimates.
pub fn weapon_strength(s: &GameState, a: &Unit, method: AttackMode) -> i32 {
    let r = s.rules();
    let d = r.unit(a.kind);
    match method {
        AttackMode::Melee => air::combat_base(s, a),
        AttackMode::Ranged | AttackMode::Bombard => {
            let base = i32::from(if method == AttackMode::Ranged {
                d.ranged
            } else {
                d.bombard
            });
            if base == 0 {
                return 0;
            }
            let channel = if method == AttackMode::Ranged {
                Channel::FormationStrength
            } else {
                Channel::BombardFormationStrength
            };
            base + modifiers::unit_bonus(s, a, channel)
        }
        AttackMode::Theological => 0,
    }
}

/// Unit influence and Homeland both evaluate bombard against a unit.
/// Tactical retreat instead compares only melee and ranged weapons.
pub fn influence_strength(s: &GameState, u: &Unit) -> i32 {
    let bombard = weapon_strength(s, u, AttackMode::Bombard);
    let against_unit = if bombard > 0 {
        bombard - 17
    } else {
        weapon_strength(s, u, AttackMode::Ranged)
    };
    weapon_strength(s, u, AttackMode::Melee).max(against_unit)
}

pub(super) fn versus_unit(
    s: &GameState,
    unit: &Unit,
    opponent: &Unit,
    method: AttackMode,
    attacking: bool,
    defeated: bool,
) -> u16 {
    let r = s.rules();
    if !eligible(r, unit)
        || (!attacking && !r.unit(unit.kind).is_combat())
        || method == AttackMode::Theological
    {
        return 0;
    }
    if unit.level >= 1
        && s.players()
            .get(opponent.owner)
            .is_some_and(|p| matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities))
    {
        return 1;
    }
    let (a, b) = if attacking {
        (unit, opponent)
    } else {
        (opponent, unit)
    };
    let attack = weapon_strength(s, a, method);
    let defense = air::combat_base(s, b);
    if attack <= 0 || defense <= 0 {
        return 0;
    }
    let (other, own) = if attacking {
        (defense, attack)
    } else {
        (attack, defense)
    };
    let ratio = (if defeated { 2 } else { 1 }) * other * 256 / own;
    let base = if method == AttackMode::Melee { 2 } else { 1 };
    let raw = base + i32::from(attacking) + (ratio + 255) / 256;
    modified(s, unit, raw, attacking).min(8)
}

/// Use the original strike, before a blocked retreat can replace its
/// damage. Air and district exchanges already resolved their weapon mode.
pub(super) fn primary(
    s: &GameState,
    plan: AttackPlan,
    nums: &CombatForecast,
    exchange: &air::Exchange,
) -> (u16, u16) {
    let r = s.rules();
    let attacker = s.units().get(plan.attacker).unwrap();
    let CombatTarget::Unit(id) = plan.target else {
        return (exchange.attacker_xp, 0);
    };
    if !plan.priority && r.unit(attacker.kind).domain == Domain::Air {
        return (exchange.attacker_xp, exchange.defender_xp);
    }
    let defender = s.units().get(id).unwrap();
    if plan.mode == AttackMode::Melee && !r.unit(defender.kind).is_combat() {
        return (0, 0);
    }
    let defeated = nums.defender_damage >= i32::from(defender.hp);
    (
        versus_unit(s, attacker, defender, plan.mode, true, defeated),
        versus_unit(
            s,
            defender,
            attacker,
            plan.mode,
            false,
            defeated && plan.mode == AttackMode::Melee,
        ),
    )
}

/// Expected credit to the initiating unit at the forecast damage roll.
/// Joint-war awards are independent and use the unclipped award.
pub fn forecast_experience(state: &crate::state::GameState, plan: AttackPlan) -> u16 {
    let (nums, exchange) = simulate(state, plan, || COMBAT_FORECAST_ROLL);
    let attacker = state.units().get(plan.attacker).unwrap();
    if nums.attacker_damage >= i32::from(attacker.hp) {
        return 0;
    }
    let (xp, _) = primary(state, plan, &nums, &exchange);
    crate::progression::experience::credited(state, attacker, xp)
}

pub(super) fn award(
    w: &mut WorldMut<'_>,
    unit: UnitId,
    xp: u16,
    opponent: Option<PlayerId>,
    location: PlotId,
) {
    change(w, unit, xp);
    share(w, unit, xp, opponent, location);
}

pub(crate) fn joint_war(s: &GameState, opponent: PlayerId) -> Option<(c6_core::BitMask64, u32)> {
    if s.players()
        .get(opponent)
        .is_none_or(|p| p.kind == PlayerKind::Barbarian)
    {
        return None;
    }
    let at_war = || {
        s.players()
            .iter()
            .filter(|(id, p)| p.alive && p.kind == PlayerKind::Major && s.is_at_war(*id, opponent))
    };
    // The last qualifying major supplies the range. Eligible allies are
    // visited in player and unit order, replacing only on strictly less distance.
    let (source, range) = at_war()
        .filter_map(|(id, _)| {
            let range = Evaluation::for_player(s, id)
                .sum_i32(TargetKind::Player, Channel::JointWarExperienceRange);
            (range > 0).then_some((id, range as u32))
        })
        .last()?;
    let mut partners = c6_core::BitMask64::bit(source.index());
    for (id, _) in at_war() {
        if s.diplomacy().get(source, id).alliance {
            partners.insert(id.index());
        }
    }
    Some((partners, range))
}

pub(super) fn share(
    w: &mut WorldMut<'_>,
    unit: UnitId,
    xp: u16,
    opponent: Option<PlayerId>,
    location: PlotId,
) {
    let r = w.rules();
    if xp == 0 {
        return;
    }
    let Some(opponent) = opponent else { return };
    let s = w.state();
    let combatant = s.units().get(unit).unwrap().owner;
    let Some((partners, range)) = joint_war(s, opponent) else {
        return;
    };
    let mut nearest = None;
    let mut best = range + 1;
    for (pid, p) in s.players().iter() {
        if pid == combatant || !partners.contains(pid.index()) {
            continue;
        }
        for id in p.units_in_slot_order() {
            let Some(u) = s.units().get(id) else { continue };
            if !r.unit(u.kind).is_combat() || u.can_promote() {
                continue;
            }
            let distance = s.board().geometry().distance(u.plot, location);
            if distance < best {
                best = distance;
                nearest = Some(id);
            }
        }
    }
    if let Some(id) = nearest {
        change(w, id, xp);
    }
}

pub(super) fn kill_points(w: &mut WorldMut<'_>, winner: UnitId, loser: UnitId) {
    let r = w.rules();
    use crate::progression::great_people;
    let s = w.state();
    let victor = s.units().get(winner).unwrap();
    let victim = s.units().get(loser).unwrap();
    let owner = victor.owner;
    let defeated = victim.owner;
    let tags = r.unit(victor.kind).flags.ability_tags;
    let strength = air::combat_base(s, victim);
    let heal = modifiers::unit_bonus(s, victor, Channel::PostCombatHeal);
    let reward = |channel| {
        s.game_speed()
            .adjust(strength * modifiers::unit_bonus(s, victor, channel) / 100)
    };
    let faith = reward(Channel::KillFaithPercent);
    let mut gold = reward(Channel::KillGoldPercent);
    if r.unit(victim.kind).domain == c6_rules::Domain::Sea {
        gold += reward(Channel::NavalKillGoldPercent);
    }
    let points = modifiers::unit_bonus(s, victor, Channel::GeneralPointsOnKill);
    let survives = victor.hp > 0;
    if heal > 0 && survives {
        w.set_unit_hp(
            winner,
            w.unit(winner)
                .hp
                .saturating_add(heal as i16)
                .min(crate::state::Unit::MAX_HP),
        );
    }
    if points > 0 && great_people::can_earn_class(w.state(), owner, GreatPersonClass::General) {
        great_people::change_points(w, owner, GreatPersonClass::General, points * 100);
    }
    if gold > 0 {
        w.change_gold(owner, i64::from(gold) * 100);
    }
    if faith > 0 {
        w.change_faith(owner, i64::from(faith) * 100);
    }
    let s = w.state();
    if !s
        .players()
        .get(defeated)
        .is_some_and(|p| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
        || !s.has_city_state_bonus(owner, CityState::Wolin)
    {
        return;
    }
    let class = if tags.matches(c6_rules::AbilityTags::GENERAL) {
        GreatPersonClass::General
    } else if tags.matches(c6_rules::AbilityTags::FIGHTING_SHIPS) {
        GreatPersonClass::Admiral
    } else {
        return;
    };
    let points = s.game_speed().adjust(strength * 25 / 100);
    if points > 0 && great_people::can_earn_class(s, owner, class) {
        great_people::change_points(w, owner, class, points * 100);
    }
}

#[cfg(test)]
mod impi;

pub(super) fn victory_loyalty(w: &mut WorldMut<'_>, winner: UnitId, defeated: PlayerId) {
    let s = w.state();
    let Some(victor) = s.units().get(winner) else {
        return;
    };
    let owner = victor.owner;
    if s.players().get(owner).unwrap().leader == Some(c6_rules::Leader::Lautaro)
        && let Some(city) = s
            .board()
            .city_owner(victor.plot)
            .filter(|&id| s.cities().get(id).is_some_and(|c| c.owner == defeated))
    {
        let golden = s.players().get(defeated).unwrap().ages.age.is_golden();
        w.change_city_loyalty(city, -256 * if golden { 40 } else { 20 });
    }
}
