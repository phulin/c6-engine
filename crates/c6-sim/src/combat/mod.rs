//! Unified combat domain: strength evaluation, target assessment, forecasting,
//! and resolution.
//!
//! Architectural guarantee: forecasts and live execution call the EXACT SAME
//! `evaluate_unit_strength`, `evaluate_city_defense`, and `compute_damage` functions.

pub mod air;
mod conquest;
pub mod formations;
pub mod occupation;
pub mod strikes;
mod theology;
pub mod weapons;
pub use strikes::apply_city_strike;

use crate::modifiers::{self, CombatEvalFacts, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::{CityId, EntityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, Channel, CompiledRules, Domain, TargetKind, UnitClass};
use c6_state::{GameState, StandingOrder, Unit, WorldMut};

pub const COMBAT_BASE_DAMAGE: i32 = 24;
pub const COMBAT_MAX_EXTRA_DAMAGE: u32 = 12; // uniform 0..=11
pub const COMBAT_FORECAST_ROLL: i32 = 6; // midpoint (24 + 6 = 30)
pub const COMBAT_POWER_SCALING: f64 = 0.04;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CombatTarget {
    Unit(UnitId),
    City(CityId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CombatForecast {
    pub attacker_strength: i32,
    pub defender_strength: i32,
    pub defender_damage: i32,
    pub attacker_damage: i32,
    pub wall_damage: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CombatOutcome {
    pub attacker_strength: i32,
    pub defender_strength: i32,
    pub defender_damage: i32,
    pub attacker_damage: i32,
    pub wall_damage: i32,
    pub defender_killed: bool,
    pub attacker_killed: bool,
    pub city_captured: Option<CityId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CombatError {
    UnknownUnit,
    NotOwned,
    CannotAttack,
    UnsupportedMode,
    OutOfRange,
    NotVisible,
    NoValidTarget,
    NotAtWar,
    CityCannotStrike,
}

mod damage;
pub use damage::compute_damage;

/// Health damage penalty: up to `-10` CS linearly with missing HP.
#[inline]
pub fn health_penalty(hp: i16, max_hp: i16) -> i32 {
    if hp >= max_hp || max_hp <= 0 {
        return 0;
    }
    let missing = (max_hp - hp).max(0) as i32;
    let pct_damaged = (missing * 100) / max_hp as i32;
    -(pct_damaged / 10)
}

/// Count friendly adjacent combat units for Flanking/Support using `SimRuntime::units_at` (O(1) spatial!).
fn count_adjacent_allies(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    owner: PlayerId,
    exclude: UnitId,
    around: PlotId,
    flanking: bool,
) -> i32 {
    let mut count = 0i32;
    for n in state.board().geometry().neighbors_raw(around) {
        let Some(n) = n.into_option() else { continue };
        for uid in runtime.units_at(n) {
            if uid == exclude {
                continue;
            }
            let Some(other) = state.units().get(uid) else {
                continue;
            };
            if other.owner != owner || other.hp <= 0 {
                continue;
            }
            let def = rules.unit(other.kind);
            if !def.is_combat() || def.domain == Domain::Air {
                continue;
            }
            if flanking && other.embarked {
                continue;
            }
            count += 1;
        }
    }
    count
}

/// Terrain, feature, improvement, and fortification defense bonus on `plot`.
pub fn terrain_defense_bonus(rules: &CompiledRules, state: &GameState, plot: PlotId) -> i32 {
    let b = state.board();
    let mut bonus = 0;
    if b.is_hills(plot) {
        bonus += 3;
    }
    bonus += b.feature(plot).defense_modifier();
    if let Some(imp) = b.improvement(plot)
        && !b.is_improvement_pillaged(plot)
    {
        bonus += rules.improvement(imp).defense_bonus;
    }
    bonus
}

/// Single authoritative combat strength evaluator for a unit (used by BOTH forecast and resolution).
pub fn evaluate_unit_strength(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    unit_id: UnitId,
    attacking: bool,
    method: AttackMode,
    opponent: Option<CombatTarget>,
    attacker_plot: PlotId,
    defender_plot: PlotId,
) -> i32 {
    let Some(unit) = state.units().get(unit_id) else {
        return 0;
    };
    let def = rules.unit(unit.kind);

    if method == AttackMode::Theological {
        return theology::strength(rules, state, unit);
    }

    // 1. Base strength for this role.
    let base = if attacking {
        match method {
            AttackMode::Melee => def.melee as i32,
            AttackMode::Ranged => def.ranged as i32,
            AttackMode::Bombard => def.bombard as i32,
            AttackMode::Theological => unreachable!(),
        }
    } else if def.anti_air > 0
        && matches!(opponent, Some(CombatTarget::Unit(id))
        if state.units().get(id).is_some_and(|u| rules.unit(u.kind).domain == Domain::Air))
    {
        def.anti_air.max(def.melee) as i32
    } else if unit.embarked {
        let era = state
            .players()
            .get(unit.owner)
            .map_or(state.world_era(), |p| p.era);
        [10, 15, 15, 30, 35, 50, 55, 55, 55][era as usize]
    } else {
        def.melee as i32
    };
    if base <= 0 {
        return 0;
    }

    let mut total = base;
    if unit.hp < Unit::MAX_HP {
        let discount = modifiers::unit_bonus(rules, state, unit, Channel::WoundPenaltyDiscount);
        total += health_penalty(unit.hp, Unit::MAX_HP) * (100 - discount) / 100;
    }

    let (opp_unit, opp_owner, opp_is_site) = match opponent {
        Some(CombatTarget::Unit(oid)) => {
            let ou = state.units().get(oid);
            (ou, ou.map(|u| u.owner), false)
        }
        Some(CombatTarget::City(cid)) => (None, state.cities().get(cid).map(|c| c.owner), true),
        None => (None, None, false),
    };
    let opp_def = opp_unit.map(|u| rules.unit(u.kind));
    let opp_class = opp_def.map(|d| d.class);

    // 2. Unified declarative modifiers (policies, governments, promotions, wonders, units).
    let eval_ctx = EvalContext {
        friendly_territory: None,
        enemy_territory: None,
        adjacency: 0,
        work: None,
        player: unit.owner,
        city: state.board().city_owner(unit.plot),
        unit: Some(unit_id),
        plot: Some(unit.plot),
        target_unit_kind: Some(unit.kind),
        great_person: None,
        combat: Some(CombatEvalFacts {
            attacking,
            method,
            opponent_owner: opp_owner,
            opponent_class: opp_class,
            opponent_era: opp_def.map(|d| d.era),
            opponent_domain: opp_def.map(|d| d.domain),
            opponent_fortified: opp_unit.is_some_and(|u| u.fortified_turns > 0),
            opponent_is_barbarian: opp_owner
                .is_some_and(|o| modifiers::is_barbarian_player(state, o)),
            opponent_is_wounded: opp_unit.is_some_and(|u| u.hp < Unit::MAX_HP),
            opponent_is_site: opp_is_site,
            defender_plot,
        }),
    };
    total += modifiers::sum_i32(
        rules,
        state,
        TargetKind::Combat,
        Channel::CombatStrength,
        &eval_ctx,
    );

    // 3. Class matchups & standard penalties.
    if let Some(oc) = opp_class {
        match (def.class, oc) {
            (UnitClass::AntiCavalry, UnitClass::LightCavalry | UnitClass::HeavyCavalry) => {
                total += 10;
            }
            (UnitClass::Melee, UnitClass::AntiCavalry) => {
                total += 5;
            }
            _ => {}
        }
    }
    if attacking {
        if method == AttackMode::Melee
            && unit.embarked
            && !modifiers::has_ability(rules, state, unit, c6_rules::RuleFlag::IgnoresRiverPenalty)
        {
            total -= 10;
        }
        if method == AttackMode::Ranged && def.class == UnitClass::Ranged {
            if opp_is_site
                || (def.domain == Domain::Land && opp_def.is_some_and(|d| d.domain == Domain::Sea))
            {
                total -= 17;
            }
        }
        if method == AttackMode::Bombard
            && def.class == UnitClass::Siege
            && opp_def.is_some_and(|d| d.domain == Domain::Land)
        {
            total -= 17;
        }
    } else {
        // Defending terrain, feature, fort, fortification, and river crossing.
        if !unit.embarked && def.domain == Domain::Land {
            total += terrain_defense_bonus(rules, state, defender_plot);
            total += (unit.fortified_turns.min(2) as i32) * 3;
        }
        if method == AttackMode::Melee
            && state.board().crosses_river(attacker_plot, defender_plot)
            && !opp_unit.is_some_and(|u| {
                modifiers::has_ability(rules, state, u, c6_rules::RuleFlag::IgnoresRiverPenalty)
            })
        {
            total += 5;
        }
    }

    // 4. Great General aura (+5 CS for land combat units within 2 tiles of friendly Great General).
    if def.domain == Domain::Land {
        let mut has_general = false;
        state
            .board()
            .geometry()
            .for_each_in_radius(unit.plot, 2, |p, _| {
                if has_general {
                    return;
                }
                for uid in runtime.units_at(p) {
                    if let Some(other) = state.units().get(uid)
                        && other.owner == unit.owner
                        && rules.unit(other.kind).flags.general_aura
                    {
                        has_general = true;
                        break;
                    }
                }
            });
        if has_general {
            total += 5;
        }
    }

    // 5. Flanking & Support (+2 per adjacent friendly combat unit once Military Tradition unlocked).
    if method == AttackMode::Melee
        && !opp_is_site
        && rules.flanking_civic.is_some_and(|c| {
            state
                .players()
                .get(unit.owner)
                .is_some_and(|p| p.has_civic(c))
        })
    {
        let allies = count_adjacent_allies(
            rules,
            state,
            runtime,
            unit.owner,
            unit_id,
            defender_plot,
            attacking,
        );
        total += allies * 2;
    }

    total.max(1)
}

/// Authoritative city defensive strength (Civ VI formula).
pub fn evaluate_city_defense(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    city_id: CityId,
) -> i32 {
    let Some(city) = state.cities().get(city_id) else {
        return 1;
    };
    let Some(owner) = state.players().get(city.owner) else {
        return 1;
    };
    let mut base = (owner.highest_melee_strength as i32 - 10).max(10);

    // Garrisoned friendly combat unit can raise city base defense.
    for uid in runtime.units_at(city.plot) {
        if let Some(u) = state.units().get(uid)
            && u.owner == city.owner
        {
            let def = rules.unit(u.kind);
            if def.melee > 0 && def.domain != Domain::Air {
                let garrison_cs = def.melee as i32 + health_penalty(u.hp, Unit::MAX_HP);
                base = base.max(garrison_cs);
            }
        }
    }

    // Operating buildings defense (Palace +3, Ancient Walls +3, Medieval Walls +3, etc.).
    for b_idx in city.buildings.iter_ones() {
        if !city.pillaged_buildings.contains(b_idx) {
            base += rules.buildings[b_idx].defense;
        }
    }

    // +2 per completed unpillaged non-center district.
    let extra_districts = city
        .districts
        .iter()
        .filter(|&&did| {
            state
                .districts()
                .get(did)
                .is_some_and(|d| d.completed && !d.pillaged && rules.district(d.kind).specialty)
        })
        .count() as i32;
    base += extra_districts * 2;

    // Hill bonus on city tile.
    if state.board().is_hills(city.plot) {
        base += 3;
    }

    if city.outer_max_hp > 0
        && city
            .buildings
            .iter_ones()
            .any(|i| rules.buildings[i].outer_defense_hp > 0 && rules.buildings[i].defense > 0)
    {
        base += modifiers::sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::OuterDefenseStrength,
            &EvalContext::for_city(city.owner, city_id),
        );
    }

    // Wounded city penalty.
    let hp_pen = health_penalty(city.hp, city.max_hp);
    (base + hp_pen).max(1)
}

/// Authoritative city ranged strike strength.
pub fn evaluate_city_ranged_strength(state: &GameState, city_id: CityId) -> i32 {
    city_strike_strength(c6_rules::stock_rules().0, state, city_id)
}

fn city_strike_strength(rules: &CompiledRules, state: &GameState, city_id: CityId) -> i32 {
    let Some(city) = state.cities().get(city_id) else {
        return 0;
    };
    let Some(owner) = state.players().get(city.owner) else {
        return 0;
    };
    let base = (owner.highest_ranged_strength as i32)
        .max((owner.highest_melee_strength as i32 - 10).max(15));
    let pen = if city.outer_max_hp > 0 && city.outer_hp > 0 {
        health_penalty(city.outer_hp, city.outer_max_hp)
    } else {
        health_penalty(city.hp, city.max_hp)
    };
    let bonus = modifiers::sum_i32(
        rules,
        state,
        TargetKind::City,
        Channel::RangedStrikeStrength,
        &EvalContext::for_city(city.owner, city_id),
    );
    (base + pen + bonus).max(1)
}

#[derive(Clone, Copy, Debug)]
pub struct AttackPlan {
    pub interception: Option<air::Interceptor>,
    pub attacker: UnitId,
    pub mode: AttackMode,
    pub target: CombatTarget,
    pub target_plot: PlotId,
}

/// Find the primary war-enemy target on `plot` for `actor` using `mode`.
pub fn resolve_target_on_plot(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    mode: AttackMode,
    plot: PlotId,
) -> Option<CombatTarget> {
    let observer = state.players().get(actor)?;
    if mode == AttackMode::Theological {
        return runtime
            .units_at(plot)
            .find(|&id| {
                state.units().get(id).is_some_and(|u| {
                    u.owner != actor
                        && crate::visibility::sees_unit(rules, state, observer, u)
                        && u.religion.is_some()
                        && !u.embarked
                        && rules.unit(u.kind).religious_strength > 0
                })
            })
            .map(CombatTarget::Unit);
    }
    if let Some((cid, city)) = state.city_at_plot(plot)
        && state.is_at_war(actor, city.owner)
    {
        return Some(CombatTarget::City(cid));
    }
    // Prefer combat unit over civilian unit on the same plot.
    let mut best_civilian = None;
    for uid in runtime.units_at(plot) {
        let Some(u) = state.units().get(uid) else {
            continue;
        };
        if !state.is_at_war(actor, u.owner)
            || !crate::visibility::sees_unit(rules, state, observer, u)
        {
            continue;
        }
        let def = rules.unit(u.kind);
        if def.domain == Domain::Air {
            continue;
        }
        if def.is_combat() {
            return Some(CombatTarget::Unit(uid));
        } else if def.anti_air > 0 {
            best_civilian = Some(CombatTarget::Unit(uid));
        } else if mode == AttackMode::Melee && def.flags.capturable_civilian {
            best_civilian = Some(CombatTarget::Unit(uid));
        }
    }
    best_civilian
}

pub fn attack_range(
    rules: &CompiledRules,
    state: &GameState,
    unit: &Unit,
    mode: AttackMode,
) -> u32 {
    if matches!(mode, AttackMode::Melee | AttackMode::Theological) {
        return 1;
    }
    (rules.unit(unit.kind).range as i32
        + modifiers::unit_bonus(rules, state, unit, Channel::AttackRange))
    .max(0) as u32
}

pub fn attacks_per_turn(rules: &CompiledRules, state: &GameState, u: &Unit) -> u8 {
    if rules.unit(u.kind).flags.theological_attack {
        return 1;
    }
    if !rules.unit(u.kind).is_combat() {
        return 0;
    }
    (1 + modifiers::unit_bonus(rules, state, u, Channel::ExtraAttacks)).clamp(0, 255) as u8
}

pub fn prepare_unit_attack(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    attacker_id: UnitId,
    mode: AttackMode,
    target_plot: PlotId,
) -> Result<AttackPlan, CombatError> {
    let unit = state
        .units()
        .get(attacker_id)
        .ok_or(CombatError::UnknownUnit)?;
    prepare_attack_from(rules, state, runtime, actor, unit, mode, target_plot)
}

pub(crate) fn check_attack_readiness(
    rules: &CompiledRules,
    state: &GameState,
    unit: &Unit,
    mode: AttackMode,
) -> Result<(), CombatError> {
    let attacker_id = unit.id;
    if unit.hp <= 0 || unit.attacks_remaining == 0 || unit.movement.is_zero() {
        return Err(CombatError::CannotAttack);
    }
    let def = rules.unit(unit.kind);
    if def.domain == Domain::Air && state.flight(attacker_id).is_none_or(|f| f.patrol.is_some()) {
        return Err(CombatError::CannotAttack);
    }
    if !def.supports_attack_mode(mode) {
        return Err(CombatError::UnsupportedMode);
    }
    if matches!(mode, AttackMode::Bombard | AttackMode::Ranged)
        && unit.has_moved
        && !def.flags.can_attack_after_moving
        && !modifiers::has_ability(rules, state, unit, c6_rules::RuleFlag::AttackAfterMoving)
    {
        return Err(CombatError::CannotAttack);
    }
    Ok(())
}

pub(crate) fn prepare_attack_from(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    unit: &Unit,
    mode: AttackMode,
    target_plot: PlotId,
) -> Result<AttackPlan, CombatError> {
    let attacker_id = unit.id;
    if unit.owner != actor {
        return Err(CombatError::NotOwned);
    }
    check_attack_readiness(rules, state, unit, mode)?;
    let def = rules.unit(unit.kind);
    let player = state.players().get(actor).ok_or(CombatError::UnknownUnit)?;
    if !player.visible.contains(target_plot.index()) {
        return Err(CombatError::NotVisible);
    }
    let dist = state.board().geometry().distance(unit.plot, target_plot);
    let max_range = attack_range(rules, state, unit, mode);
    if dist == 0 || dist > max_range {
        return Err(CombatError::OutOfRange);
    }

    if mode == AttackMode::Melee
        && !crate::movement::melee_approach(rules, state, player, unit, target_plot)
    {
        return Err(CombatError::CannotAttack);
    }
    if matches!(mode, AttackMode::Ranged | AttackMode::Bombard)
        && def.domain != Domain::Air
        && (unit.embarked
            || !crate::visibility::clear_shot(
                rules,
                state,
                player,
                unit.plot,
                target_plot,
                Some(unit),
            ))
    {
        return Err(CombatError::CannotAttack);
    }

    let target = resolve_target_on_plot(rules, state, runtime, actor, mode, target_plot)
        .ok_or(CombatError::NoValidTarget)?;

    if mode == AttackMode::Theological
        && let CombatTarget::Unit(id) = target
        && (unit.religion.is_none()
            || unit.embarked
            || state.units().get(id).unwrap().religion == unit.religion)
    {
        return Err(CombatError::NoValidTarget);
    }

    if let CombatTarget::City(_) = target
        && mode == AttackMode::Melee
        && !def.flags.can_capture_cities
    {
        return Err(CombatError::CannotAttack);
    }

    Ok(AttackPlan {
        interception: if def.domain == Domain::Air {
            air::intercept(rules, state, runtime, unit, target_plot)
        } else {
            None
        },
        attacker: attacker_id,
        mode,
        target,
        target_plot,
    })
}

/// Deterministic preview using the exact same strength & wall scaling formulas as live combat.
pub fn forecast_attack(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    plan: AttackPlan,
) -> CombatForecast {
    simulate_numbers(
        rules,
        state,
        runtime,
        plan,
        COMBAT_FORECAST_ROLL,
        COMBAT_FORECAST_ROLL,
    )
}

fn simulate_numbers(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    plan: AttackPlan,
    atk_roll: i32,
    ret_roll: i32,
) -> CombatForecast {
    let attacker = state.units().get(plan.attacker).unwrap();
    let atk_str = evaluate_unit_strength(
        rules,
        state,
        runtime,
        plan.attacker,
        true,
        plan.mode,
        Some(plan.target),
        attacker.plot,
        plan.target_plot,
    );

    let interception_damage = plan.interception.map_or(0, |i| {
        let defense =
            i32::from(rules.unit(attacker.kind).melee) + health_penalty(attacker.hp, Unit::MAX_HP);
        compute_damage(i.strength, defense, ret_roll, Unit::MAX_HP as i32)
    });
    let mut forecast = match plan.target {
        CombatTarget::Unit(def_id) => {
            let defender = state.units().get(def_id).unwrap();
            let def_def = rules.unit(defender.kind);
            if !def_def.is_combat() && def_def.anti_air == 0 && plan.mode != AttackMode::Theological
            {
                return CombatForecast {
                    attacker_strength: atk_str,
                    defender_strength: 0,
                    defender_damage: defender.hp as i32,
                    attacker_damage: 0,
                    wall_damage: 0,
                };
            }
            let def_str = evaluate_unit_strength(
                rules,
                state,
                runtime,
                def_id,
                false,
                plan.mode,
                Some(CombatTarget::Unit(plan.attacker)),
                attacker.plot,
                defender.plot,
            );
            let mut def_dmg = compute_damage(atk_str, def_str, atk_roll, Unit::MAX_HP as i32);
            let mut atk_dmg = if matches!(plan.mode, AttackMode::Melee | AttackMode::Theological)
                && !defender.embarked
            {
                compute_damage(def_str, atk_str, ret_roll, Unit::MAX_HP as i32)
            } else {
                0
            };
            if matches!(plan.mode, AttackMode::Melee | AttackMode::Theological) {
                conquest::resolve_lethal(attacker.hp, defender.hp, &mut atk_dmg, &mut def_dmg);
            }
            CombatForecast {
                attacker_strength: atk_str,
                defender_strength: def_str,
                defender_damage: def_dmg,
                attacker_damage: atk_dmg,
                wall_damage: 0,
            }
        }
        CombatTarget::City(city_id) => {
            let city = state.cities().get(city_id).unwrap();
            let def_str = evaluate_city_defense(rules, state, runtime, city_id);
            let raw_garrison = compute_damage(atk_str, def_str, atk_roll, city.max_hp as i32);
            let (mut garrison_dmg, wall_dmg) = formations::siege_damage(
                rules,
                state,
                runtime,
                attacker,
                city,
                plan.mode,
                raw_garrison,
            );
            let mut atk_dmg = if plan.mode == AttackMode::Melee {
                compute_damage(def_str, atk_str, ret_roll, Unit::MAX_HP as i32)
            } else {
                0
            };
            if plan.mode == AttackMode::Melee {
                conquest::resolve_lethal(attacker.hp, city.hp, &mut atk_dmg, &mut garrison_dmg);
            }
            if garrison_dmg >= i32::from(city.hp)
                && state
                    .players()
                    .get(attacker.owner)
                    .is_some_and(|p| p.kind != c6_state::PlayerKind::Major)
                && !crate::lifecycle::ownership::can_raze(state, city, attacker.owner)
            {
                garrison_dmg = i32::from(city.hp) - 1;
            }
            CombatForecast {
                attacker_strength: atk_str,
                defender_strength: def_str,
                defender_damage: garrison_dmg,
                attacker_damage: atk_dmg,
                wall_damage: wall_dmg,
            }
        }
    };
    if interception_damage > 0 {
        forecast.attacker_damage = interception_damage;
        if interception_damage >= i32::from(attacker.hp) {
            forecast.defender_damage = 0;
            forecast.wall_damage = 0;
        }
    }
    forecast
}

pub fn apply_unit_attack(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    plan: AttackPlan,
) -> CombatOutcome {
    let atk_roll = world.gameplay_rng().below(COMBAT_MAX_EXTRA_DAMAGE) as i32;
    let ret_roll = if plan.interception.is_some()
        || matches!(plan.mode, AttackMode::Melee | AttackMode::Theological)
    {
        world.gameplay_rng().below(COMBAT_MAX_EXTRA_DAMAGE) as i32
    } else {
        0
    };
    let nums = simulate_numbers(rules, world.state(), runtime, plan, atk_roll, ret_roll);
    let experience = |s: &GameState, id, amount| {
        let bonus = s.units().get(id).map_or(0, |u| {
            modifiers::unit_bonus(rules, s, u, Channel::ExperiencePercent)
        });
        (amount * (100 + bonus).max(0) / 100) as u16
    };
    if let Some(interceptor) = plan.interception {
        let xp = experience(world.state(), interceptor.unit, 2);
        world.record_interception(interceptor.unit);
        world.edit_unit(interceptor.unit, |u| u.xp = u.xp.saturating_add(xp));
    }

    let attacker_owner = world.state().units().get(plan.attacker).unwrap().owner;
    let weariness = crate::diplomacy::weariness::Battle::unit(world.state(), attacker_owner, plan);
    let mut defender_killed = false;
    let mut attacker_killed = false;
    let mut city_captured = None;

    // Spend attacker's attack & movement.
    let unit = world.state().units().get(plan.attacker).unwrap();
    let move_after = modifiers::has_ability(
        rules,
        world.state(),
        unit,
        c6_rules::RuleFlag::MoveAfterAttack,
    );
    let stationary = modifiers::has_ability(
        rules,
        world.state(),
        unit,
        c6_rules::RuleFlag::StationaryExtraAttack,
    );
    world.edit_unit(plan.attacker, |u| {
        u.attacks_remaining = u.attacks_remaining.saturating_sub(1);
        if stationary && u.has_moved {
            u.attacks_remaining = 0;
        }
        u.movement = if move_after || u.attacks_remaining > 0 {
            u.movement.spend(MovementPoints::ONE)
        } else {
            MovementPoints::ZERO
        };
        u.acted_this_turn = true;
        u.fortified_turns = 0;
        u.standing_order = StandingOrder::None;
    });

    match plan.target {
        CombatTarget::Unit(def_id) => {
            let is_capturable = world
                .state()
                .units()
                .get(def_id)
                .is_some_and(|u| rules.unit(u.kind).flags.capturable_civilian);
            if is_capturable && plan.mode == AttackMode::Melee {
                crate::movement::capture_civilian(world, plan.attacker, def_id);
                world.move_unit(plan.attacker, plan.target_plot);
                crate::visibility::scout_discoveries(rules, world, plan.attacker);
                return CombatOutcome {
                    attacker_strength: nums.attacker_strength,
                    defender_strength: 0,
                    defender_damage: 0,
                    attacker_damage: 0,
                    wall_damage: 0,
                    defender_killed: false,
                    attacker_killed: false,
                    city_captured: None,
                };
            }

            // Apply damage & XP.
            let def_remaining_hp = {
                let mut rem = 0i16;
                let xp = experience(world.state(), def_id, 2);
                world.edit_unit(def_id, |u| {
                    u.hp = u.hp.saturating_sub(nums.defender_damage as i16);
                    u.xp = u.xp.saturating_add(xp);
                    rem = u.hp;
                });
                rem
            };
            let atk_remaining_hp = {
                let mut rem = 0i16;
                let xp_gain = experience(
                    world.state(),
                    plan.attacker,
                    if plan.mode == AttackMode::Melee { 4 } else { 2 },
                );
                world.edit_unit(plan.attacker, |u| {
                    u.hp = u.hp.saturating_sub(nums.attacker_damage as i16);
                    u.xp = u.xp.saturating_add(xp_gain);
                    rem = u.hp;
                });
                rem
            };

            if def_remaining_hp <= 0 {
                crate::world::barbarians::combat_loss(rules, world, plan.attacker, def_id);
            } else if atk_remaining_hp <= 0 {
                crate::world::barbarians::combat_loss(rules, world, def_id, plan.attacker);
            }
            if plan.mode == AttackMode::Theological
                && (def_remaining_hp <= 0 || atk_remaining_hp <= 0)
            {
                let (winner, loser) = if def_remaining_hp <= 0 {
                    (plan.attacker, def_id)
                } else {
                    (def_id, plan.attacker)
                };
                theology::victory(rules, world, winner, loser);
            }
            if plan.mode != AttackMode::Theological {
                if def_remaining_hp <= 0 && atk_remaining_hp > 0 {
                    crate::traits::kill(rules, world, plan.attacker, def_id);
                } else if atk_remaining_hp <= 0
                    && def_remaining_hp > 0
                    && plan.interception.is_none()
                {
                    crate::traits::kill(rules, world, def_id, plan.attacker);
                }
            }
            if def_remaining_hp <= 0 {
                world.remove_unit(def_id);
                defender_killed = true;
            }
            if atk_remaining_hp <= 0 {
                world.remove_unit(plan.attacker);
                attacker_killed = true;
            }
            // Melee victor advances into cleared plot (if no other enemies remain).
            if plan.mode == AttackMode::Melee && defender_killed && !attacker_killed {
                let remaining_enemy = runtime.units_at(plan.target_plot).any(|uid| {
                    uid != def_id
                        && world.state().units().get(uid).is_some_and(|u| {
                            world.state().is_at_war(attacker_owner, u.owner)
                                && rules.unit(u.kind).is_combat()
                        })
                });
                if !remaining_enemy && world.state().city_at_plot(plan.target_plot).is_none() {
                    world.move_unit(plan.attacker, plan.target_plot);
                    crate::visibility::scout_discoveries(rules, world, plan.attacker);
                    crate::world::barbarians::enter_camp(
                        rules,
                        world,
                        plan.target_plot,
                        plan.attacker,
                    );
                }
            }
        }
        CombatTarget::City(city_id) => {
            let mut city_hp_after = 0i16;
            world.edit_city(city_id, |c| {
                if nums.wall_damage > 0 {
                    c.outer_hp = c.outer_hp.saturating_sub(nums.wall_damage as i16).max(0);
                }
                c.hp = c.hp.saturating_sub(nums.defender_damage as i16).max(0);
                city_hp_after = c.hp;
            });
            let mut atk_hp_after = 0i16;
            let xp = experience(world.state(), plan.attacker, 3);
            world.edit_unit(plan.attacker, |u| {
                u.hp = u.hp.saturating_sub(nums.attacker_damage as i16);
                u.xp = u.xp.saturating_add(xp);
                atk_hp_after = u.hp;
            });
            if atk_hp_after <= 0 {
                world.remove_unit(plan.attacker);
                attacker_killed = true;
            }
            if plan.mode == AttackMode::Melee && city_hp_after <= 0 && !attacker_killed {
                city_captured = conquest::take_city(rules, world, runtime, plan.attacker, city_id);
            }
        }
    }

    if let Some(battle) = weariness {
        battle.apply(rules, world, attacker_killed, defender_killed);
    }
    CombatOutcome {
        attacker_strength: nums.attacker_strength,
        defender_strength: nums.defender_strength,
        defender_damage: nums.defender_damage,
        attacker_damage: nums.attacker_damage,
        wall_damage: nums.wall_damage,
        defender_killed,
        attacker_killed,
        city_captured,
    }
}
