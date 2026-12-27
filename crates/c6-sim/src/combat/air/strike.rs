use super::*;
use crate::combat::experience::{award, versus_unit};
use crate::{
    SimRuntime,
    combat::{AttackPlan, CombatForecast, CombatTarget, damage::damage_q8, district, strength},
};
use c6_rules::AttackMode;

#[derive(Default)]
pub(in crate::combat) struct Exchange {
    // A location attack reports the last support exchange's attack
    // modifier. Without support the aircraft just displays GetCombat.
    pub location_strength_q8: i32,
    pub from_interceptor: i32,
    pub from_anti_air: i32,
    pub interceptor_damage: i32,
    pub interceptor_xp: u16,
    pub attacker_xp: u16,
    pub defender_xp: u16,
    pub support_kill: Option<UnitId>,
}

impl Exchange {
    pub(in crate::combat) fn apply_support(
        &self,
        rules: &CompiledRules,
        world: &mut WorldMut<'_>,
        attacker: UnitId,
        interceptor: Option<UnitId>,
        location: PlotId,
    ) {
        // Interception deaths emit notifications, but AwardPostCombatEffects
        // only considers the primary unit pair. Support never earns a
        // separate heal or yield, even on location and district missions.
        if let Some(id) = interceptor {
            world.record_interception(id);
            world.edit_unit(id, |u| {
                u.hp -= self.interceptor_damage as i16;
            });
            award(
                rules,
                world,
                id,
                self.interceptor_xp,
                Some(world.state().units().get(attacker).unwrap().owner),
                location,
            );
            if world.state().units().get(id).unwrap().hp <= 0 {
                world.delay_unit_death(id);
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
    target: CombatTarget,
    projection: Option<Projection>,
    mut roll: impl FnMut() -> i32,
) -> (i32, Exchange) {
    let mut exchange = Exchange {
        location_strength_q8: combat_base(rules, state, plane) * 256,
        ..Default::default()
    };
    let strength = |id, attacking, method, target| {
        strength::observed_strength_q8(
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
            projection,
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
        exchange.location_strength_q8 = a;
        let b = defense(id, method);
        exchange.from_interceptor = hit(b, a, roll());
        incoming += exchange.from_interceptor;
        exchange.interceptor_damage = hit(a, b, roll());
        exchange.interceptor_xp = versus_unit(
            rules,
            state,
            interceptor,
            plane,
            method,
            false,
            !matches!(target, CombatTarget::Unit(_))
                && exchange.interceptor_damage >= i32::from(interceptor.hp),
        );
        if matches!(target, CombatTarget::Location(_)) {
            exchange.attacker_xp =
                versus_unit(rules, state, plane, interceptor, method, true, false);
        }
        if incoming >= i32::from(plane.hp) {
            exchange.support_kill = Some(id);
        }
    }
    if let Some(id) = support.anti_air {
        // AA proposes ranged combat but uses the aircraft's melee base.
        let a = strength(plane.id, true, AttackMode::Ranged, CombatTarget::Unit(id));
        exchange.location_strength_q8 = a;
        let b = defense(id, AttackMode::Ranged);
        exchange.from_anti_air = hit(b, a, roll());
        incoming += exchange.from_anti_air;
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
    roll: impl FnMut() -> i32,
) -> (CombatForecast, Exchange) {
    simulate_for(rules, state, runtime, plan, None, roll)
}

pub(super) fn simulate_for(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    plan: AttackPlan,
    projection: Option<Projection>,
    mut roll: impl FnMut() -> i32,
) -> (CombatForecast, Exchange) {
    let plane = state.units().get(plan.attacker).unwrap();
    let (mut incoming, mut exchange) = support_exchange(
        rules,
        state,
        runtime,
        plane,
        plan.target_plot,
        plan.defense,
        plan.target,
        projection,
        &mut roll,
    );
    if let CombatTarget::Location(plot) = plan.target {
        return (
            CombatForecast {
                capture: None,
                pillaged: defense::can_pillage(rules, state, plane, plot, incoming)
                    && defense::pillage_target(rules, state, plot).is_some(),
                attacker_damage: incoming,
                attacker_strength: (exchange.location_strength_q8 + 128) >> 8,
                defender_strength: 0,
                defender_damage: 0,
                wall_damage: 0,
            },
            exchange,
        );
    }
    let strength = |id, attacking, method, target| {
        strength::observed_strength_q8(
            rules,
            state,
            runtime,
            id,
            attacking,
            method,
            Some(target),
            position(rules, state, plane),
            plan.target_plot,
            projection.map_or(strength::StrengthRole::Primary, |p| {
                strength::StrengthRole::Projected(p.viewer)
            }),
            projection,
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
            let mut arrival;
            let mut u = primary.unwrap();
            if let Some(p) = projection
                && u.plot != plan.target_plot
            {
                arrival = *u;
                arrival.embarked = crate::movement::projected_embarked(
                    rules,
                    state,
                    p.viewer,
                    u,
                    plan.target_plot,
                );
                arrival.plot = plan.target_plot;
                u = &arrival;
            }
            let target = rules.unit(u.kind);
            let b = defense(id, method);
            // The civilian branch checks the base weapon, before
            // wounds and negative fuel modifiers, and draws no roll.
            let damage = if target.anti_air == 0 && combat_base(rules, state, u) == 0 {
                crate::combat::CIVILIAN_DAMAGE
            } else {
                hit(a, b, roll())
            };
            if target.class == UnitClass::AirFighter || target.anti_air > 0 {
                incoming += hit(b, a, roll());
            }
            exchange.attacker_xp = versus_unit(
                rules,
                state,
                plane,
                u,
                method,
                true,
                damage >= i32::from(u.hp),
            );
            exchange.defender_xp = versus_unit(rules, state, u, plane, method, false, false);
            (b, damage, 0)
        }
        CombatTarget::Location(_) => unreachable!(),
        CombatTarget::City(_) | CombatTarget::District(_) => {
            let site = district::defenses(rules, state, runtime, plan.target);
            let b = site.against(rules, state, plane.owner);
            let (bypass, percent) = crate::combat::formations::siege_support(
                rules,
                state,
                runtime,
                plane,
                plan.target_plot,
                site.capacity,
                method,
            );
            let (damage, wall) = site.hits(a, b, bypass, percent, roll);
            if site.hp > 0 {
                exchange.attacker_xp = district::experience(
                    rules,
                    state,
                    plane.id,
                    site.owner,
                    incoming >= i32::from(plane.hp),
                );
            }
            (
                b,
                district::garrison_damage(state, plane.owner, plan.target, damage),
                wall,
            )
        }
    };
    (
        CombatForecast {
            capture: None,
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

/// Damage by supporting member, separate from the primary defender's
/// retaliation. Hidden units affect damage without disclosing their IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forecast {
    pub target: CombatTarget,
    pub combat: CombatForecast,
    pub visible_defense: Defense,
    pub from_interceptor: i32,
    pub from_anti_air: i32,
    pub to_interceptor: i32,
}

pub fn forecast(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
) -> Option<Forecast> {
    let observer = state.players().get(actor)?;
    let u = state.units().get(unit).filter(|u| u.owner == actor)?;
    let def = rules.unit(u.kind);
    if def.domain != Domain::Air || plot.index() >= state.board().plot_count() {
        return None;
    }
    let mode = if def.bombard > def.ranged {
        AttackMode::Bombard
    } else {
        AttackMode::Ranged
    };
    let plan =
        crate::combat::prepare_unit_attack(rules, state, runtime, actor, unit, mode, plot).ok()?;
    let (combat, exchange) = simulate(rules, state, runtime, plan, || {
        crate::combat::COMBAT_FORECAST_ROLL
    });
    Some(Forecast::new(
        plan,
        combat,
        plan.defense.visible_to(rules, state, observer),
        &exchange,
    ))
}

impl Forecast {
    pub(super) fn new(
        plan: AttackPlan,
        combat: CombatForecast,
        visible_defense: Defense,
        exchange: &Exchange,
    ) -> Self {
        Self {
            target: plan.target,
            combat,
            visible_defense,
            from_interceptor: exchange.from_interceptor,
            from_anti_air: exchange.from_anti_air,
            to_interceptor: exchange.interceptor_damage,
        }
    }
}
