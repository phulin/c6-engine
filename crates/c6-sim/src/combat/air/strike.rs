use super::{defense::combat_base, *};
use crate::{
    SimRuntime,
    combat::{AttackPlan, CombatForecast, CombatTarget, damage::damage_q8, district, strength},
};
use c6_rules::AttackMode;
use c6_state::PlayerKind;

#[derive(Default)]
pub(in crate::combat) struct Exchange {
    pub interceptor_damage: i32,
    pub interceptor_xp: u16,
    pub attacker_xp: u16,
    pub defender_xp: u16,
    pub support_kill: Option<UnitId>,
}

fn experience(
    rules: &CompiledRules,
    state: &GameState,
    unit: &Unit,
    opponent: &Unit,
    attack: i32,
    defense: i32,
    method: AttackMode,
    attacking: bool,
    kill: bool,
) -> u16 {
    if !rules.unit(unit.kind).is_combat()
        || rules.unit(unit.kind).promotion_class == UnitClass::GiantDeathRobot
    {
        return 0;
    }
    if unit.level >= 1
        && state
            .players()
            .get(opponent.owner)
            .is_some_and(|p| matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities))
    {
        return 1;
    }
    if attack <= 0 || defense <= 0 {
        return 0;
    }
    let (other, own) = if attacking {
        (defense, attack)
    } else {
        (attack, defense)
    };
    let ratio = (if kill { 2 } else { 1 }) * other * 256 / own;
    let base = if method == AttackMode::Melee { 2 } else { 1 };
    let raw = base + i32::from(attacking) + (ratio + 255) / 256;
    let modifier = modifiers::unit_bonus(rules, state, unit, Channel::ExperiencePercent);
    ((raw * (100 + modifier) + 99) / 100).clamp(0, 10) as u16
}

impl Exchange {
    pub(in crate::combat) fn apply_support(
        &self,
        rules: &CompiledRules,
        world: &mut WorldMut<'_>,
        attacker: UnitId,
        interceptor: Option<UnitId>,
    ) {
        if let Some(killer) = self.support_kill {
            crate::traits::kill(rules, world, killer, attacker);
        }
        if let Some(id) = interceptor {
            world.record_interception(id);
            world.edit_unit(id, |u| {
                u.hp -= self.interceptor_damage as i16;
                u.xp = u.xp.saturating_add(self.interceptor_xp);
            });
            if world.state().units().get(id).unwrap().hp <= 0 {
                crate::traits::kill(rules, world, attacker, id);
                world.remove_unit(id);
            }
        }
    }
}

pub(in crate::combat) fn support_exchange(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    plane: &Unit,
    plot: PlotId,
    support: Defense,
    location: bool,
    mut roll: impl FnMut() -> i32,
) -> (i32, Exchange) {
    let mut exchange = Exchange::default();
    let def = rules.unit(plane.kind);
    let strength = |id, attacking, method, target| {
        strength::unit_strength_q8(
            rules,
            state,
            runtime,
            id,
            attacking,
            method,
            Some(target),
            position(rules, state, plane),
            plot,
            if attacking && matches!(target, CombatTarget::Unit(uid) if support.anti_air==Some(uid))
            {
                strength::StrengthRole::AgainstBattery
            } else {
                strength::StrengthRole::Primary
            },
        )
    };
    let defense = |id, method| strength(id, false, method, CombatTarget::Unit(plane.id));
    let hit = |a, b, r| damage_q8(a, b, r, 100, 0);
    let mut incoming = 0;
    // XP2 generates every exchange before applying any casualties. Both
    // supporting attacks face the plane's original melee strength.
    if let Some(id) = support.interceptor {
        let interceptor = state.units().get(id).unwrap();
        let method = AttackMode::Melee;
        let a = strength(plane.id, true, method, CombatTarget::Unit(id));
        let b = defense(id, method);
        incoming += hit(b, a, roll());
        exchange.interceptor_damage = hit(a, b, roll());
        exchange.interceptor_xp = experience(
            rules,
            state,
            interceptor,
            plane,
            i32::from(def.melee),
            combat_base(rules, state, interceptor),
            method,
            false,
            location && exchange.interceptor_damage >= i32::from(interceptor.hp),
        );
        if location {
            exchange.attacker_xp = experience(
                rules,
                state,
                plane,
                interceptor,
                i32::from(def.melee),
                combat_base(rules, state, interceptor),
                method,
                true,
                false,
            );
        }
        if incoming >= i32::from(plane.hp) {
            exchange.support_kill = Some(id);
        }
    }
    if let Some(id) = support.anti_air {
        // AA proposes ranged combat but uses the aircraft's melee base.
        let a = strength(plane.id, true, AttackMode::Ranged, CombatTarget::Unit(id));
        let b = defense(id, AttackMode::Ranged);
        incoming += hit(b, a, roll());
        if incoming >= i32::from(plane.hp) {
            exchange.support_kill.get_or_insert(id);
        }
    }
    (incoming, exchange)
}

pub(in crate::combat) fn simulate(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    plan: AttackPlan,
    mut roll: impl FnMut() -> i32,
) -> (CombatForecast, Exchange) {
    let plane = state.units().get(plan.attacker).unwrap();
    let def = rules.unit(plane.kind);
    let (mut incoming, mut exchange) = support_exchange(
        rules,
        state,
        runtime,
        plane,
        plan.target_plot,
        plan.defense,
        matches!(plan.target, CombatTarget::Location(_)),
        &mut roll,
    );
    if let CombatTarget::Location(plot) = plan.target {
        let remaining = i32::from(plane.hp) - incoming;
        return (
            CombatForecast {
                pillaged: remaining >= required_hp(rules, state, plane)
                    && defense::pillage_target(rules, state, plot).is_some(),
                attacker_damage: incoming,
                attacker_strength: i32::from(def.melee),
                defender_strength: 0,
                defender_damage: 0,
                wall_damage: 0,
            },
            exchange,
        );
    }
    let strength = |id, attacking, method, target| {
        strength::unit_strength_q8(
            rules,
            state,
            runtime,
            id,
            attacking,
            method,
            Some(target),
            position(rules, state, plane),
            plan.target_plot,
            strength::StrengthRole::Primary,
        )
    };
    let defense = |id, method| strength(id, false, method, CombatTarget::Unit(plane.id));
    let hit = |a, b, r| damage_q8(a, b, r, 100, 0);
    let primary = match plan.target {
        CombatTarget::Unit(id) => state.units().get(id),
        _ => None,
    };
    let method = if primary.is_some_and(|u| rules.unit(u.kind).domain == Domain::Air) {
        AttackMode::Melee
    } else {
        plan.mode
    };
    // GetAttackStrengthModifier already includes starting wounds. The
    // additional strike penalty uses total damage after both defenses.
    let a = strength(plane.id, true, method, plan.target)
        - strength::wound_q8(
            rules,
            state,
            plane,
            i32::from(Unit::MAX_HP - plane.hp) + incoming,
        );
    let (b, damage, wall) = match plan.target {
        CombatTarget::Unit(id) => {
            let u = primary.unwrap();
            let target = rules.unit(u.kind);
            let b = defense(id, method);
            let damage = if b == 0 { 65 } else { hit(a, b, roll()) };
            if target.class == UnitClass::AirFighter || target.anti_air > 0 {
                incoming += hit(b, a, roll());
            }
            let atk = i32::from(match method {
                AttackMode::Ranged => def.ranged,
                AttackMode::Bombard => def.bombard,
                _ => def.melee,
            });
            let base = combat_base(rules, state, u);
            exchange.attacker_xp = experience(
                rules,
                state,
                plane,
                u,
                atk,
                base,
                method,
                true,
                damage >= i32::from(u.hp),
            );
            exchange.defender_xp =
                experience(rules, state, u, plane, atk, base, method, false, false);
            (b, damage, 0)
        }
        CombatTarget::Location(_) => unreachable!(),
        CombatTarget::City(_) | CombatTarget::District(_) => {
            let site = district::defenses(rules, state, runtime, plan.target);
            let b = site.strength;
            let damage = damage_q8(a, b, roll(), site.max_hp, site.mitigation);
            let outer = damage_q8(a, b, roll(), site.max_hp, 0);
            let wall = if site.outer_hp <= 0 {
                0
            } else if method == AttackMode::Ranged {
                outer / 2
            } else {
                outer
            };
            let modifier = modifiers::unit_bonus(rules, state, plane, Channel::ExperiencePercent);
            if site.hp > 0 {
                let xp = if incoming >= i32::from(plane.hp) {
                    10
                } else {
                    3
                };
                exchange.attacker_xp = ((xp * (100 + modifier) + 99) / 100).max(0) as u16;
            }
            (b, damage, wall)
        }
    };
    (
        CombatForecast {
            pillaged: false,
            attacker_strength: (a + 128) >> 8,
            defender_strength: (b + 128) >> 8,
            attacker_damage: incoming,
            defender_damage: damage,
            wall_damage: wall,
        },
        exchange,
    )
}
