//! Unified combat domain: strength evaluation, target assessment, forecasting,
//! and resolution.
//!
//! Forecasts and execution share strength and damage calculations, retaining
//! Q8 precision until the displayed strengths are rounded.

mod advance;
pub mod air;
mod capture;
pub use capture::CapturePreview;
mod conquest;
mod experience;
pub(crate) mod history;
pub use experience::{forecast_experience, influence_strength, weapon_strength};
mod observation;
pub(crate) use observation::Reach;
pub use observation::{attack_range, observed_range};
mod priority;
mod retreat;
pub use priority::prepare_priority_target;

pub mod formations;
pub mod occupation;
pub mod strikes;
mod theology;
pub use theology::projected_target;
pub mod weapons;
pub use strikes::apply_city_strike;

use crate::modifiers::{self, CombatEvalFacts, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::{CityId, EntityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, Channel, CompiledRules, Domain, TargetKind, UnitClass};
use c6_state::{GameState, StandingOrder, Unit, WorldMut};

const CIVILIAN_DAMAGE: i32 = 65;
pub const COMBAT_BASE_DAMAGE: i32 = 24;
pub const COMBAT_MAX_EXTRA_DAMAGE: u32 = 12; // uniform 0..=11
pub const COMBAT_FORECAST_ROLL: i32 = 6; // midpoint (24 + 6 = 30)
/// XP2 assigns the global float to a FixedPointT<8> damage parameter.
pub const COMBAT_POWER_SCALING: f64 = ((0.04_f32 * 256.0) as i32) as f64 / 256.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CombatTarget {
    Unit(UnitId),
    City(CityId),
    District(c6_core::DistrictId),
    Location(PlotId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CombatForecast {
    pub capture: Option<CapturePreview>,
    /// Whether the attack disables an improvement, building or district.
    pub pillaged: bool,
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
    pub claimed_village: bool,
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
mod district;
pub use district::besieged;
pub(crate) use district::{
    can_garrison, garrison, outer_hp as district_outer_hp, target as district_target,
};
pub(crate) mod efficiency;
pub use damage::compute_damage;
pub use efficiency::against as neutral_efficiency;

mod strength;
pub(crate) use strength::city_strike_strength;
pub use strength::*;

#[derive(Clone, Copy, Debug)]
pub struct AttackPlan {
    pub priority: bool,
    pub defense: air::Defense,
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
    if plot.index() >= state.board().plot_count()
        || !state.players().get(actor)?.visible.contains(plot.index())
    {
        return None;
    }
    if mode == AttackMode::Theological {
        return theology::target(rules, state, runtime, actor, plot, None);
    }
    if let Some(target) = district::target(rules, state, actor, plot) {
        return Some(target);
    }
    best_target(
        rules,
        state,
        runtime,
        actor,
        plot,
        mode == AttackMode::Melee,
        false,
    )
}

/// Targets::Update collects the strongest visible military unit before
/// lower-priority layers. Ground orders subsequently exclude aircraft.
pub fn field_target(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    plot: PlotId,
) -> Option<CombatTarget> {
    if plot.index() >= state.board().plot_count()
        || !state.players().get(actor)?.visible.contains(plot.index())
    {
        return None;
    }
    district::target(rules, state, actor, plot)
        .or_else(|| best_target(rules, state, runtime, actor, plot, false, true))
}

fn best_target(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    plot: PlotId,
    noncombat: bool,
    include_air: bool,
) -> Option<CombatTarget> {
    let observer = state.players().get(actor)?;
    // GetCombat(false) determines priority. Equal ratings keep the
    // first defender in the location layer's arrival order.
    runtime
        .units_at(plot)
        .filter_map(|id| state.units().get(id))
        .filter(|u| {
            let def = rules.unit(u.kind);
            u.hp > 0
                && def.on_primary_layer()
                && (include_air || def.domain != Domain::Air)
                && (def.is_combat() || noncombat)
                && state.is_at_war(actor, u.owner)
                && crate::visibility::sees_unit(rules, state, observer, u)
        })
        .min_by_key(|u| std::cmp::Reverse(air::combat_base(rules, state, u)))
        .map(|u| CombatTarget::Unit(u.id))
}

mod readiness;
pub use readiness::{air_order, can_attack_after_moving, range_order};
pub(crate) use readiness::{check_action, check_attack_readiness, ready_at};

// XP2 Unit::Instance::GetMaxNumAttacks applies COMBAT_MAX_NUM_ATTACKS
// even to civilians. Attack mode support independently gates every attack.
pub(crate) const BASE_ATTACKS: u8 = 1;

pub fn attacks_per_turn(rules: &CompiledRules, state: &GameState, u: &Unit) -> u8 {
    (i32::from(BASE_ATTACKS) + modifiers::unit_bonus(rules, state, u, Channel::ExtraAttacks))
        .clamp(0, 255) as u8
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
    prepare_attack_from(
        rules,
        state,
        runtime,
        actor,
        unit,
        mode,
        target_plot,
        Approach::Formation,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Approach {
    Formation,
    Projected,
    /// A previous projected move has already detached the naval escorts.
    Landed,
    Priority,
    RangeOrder,
}

pub(crate) fn prepare_attack_from(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    unit: &Unit,
    mode: AttackMode,
    target_plot: PlotId,
    approach: Approach,
) -> Result<AttackPlan, CombatError> {
    let priority = approach == Approach::Priority;
    let attacker_id = unit.id;
    if unit.owner != actor {
        return Err(CombatError::NotOwned);
    }
    let projected = matches!(approach, Approach::Projected | Approach::Landed);
    if approach == Approach::RangeOrder {
        // RangeAttack::CanStart checks attacks and HasMoved even in HOLD.
        // A unit with no moves will repeat these checks on activation.
        if unit.hp <= 0
            || unit.attacks_remaining == 0
            || !rules.unit(unit.kind).supports_attack_mode(mode)
            || rules.unit(unit.kind).domain != Domain::Air
                && !ready_at(rules, state, unit, mode, crate::movement::NavView::Actual)
        {
            return Err(CombatError::CannotAttack);
        }
    } else if projected {
        check_action(rules, unit, mode)?;
        if !ready_at(
            rules,
            state,
            unit,
            mode,
            crate::movement::NavView::Observed(actor),
        ) {
            return Err(CombatError::CannotAttack);
        }
    } else {
        check_attack_readiness(rules, state, unit, mode)?;
    }
    let def = rules.unit(unit.kind);
    let player = state.players().get(actor).ok_or(CombatError::UnknownUnit)?;
    if target_plot.index() >= state.board().plot_count()
        || !player.visible.contains(target_plot.index())
    {
        return Err(CombatError::NotVisible);
    }
    let dist = state
        .board()
        .geometry()
        .distance(air::position(rules, state, unit), target_plot);
    let max_range = Reach::new(rules, state, unit, mode).at(
        rules,
        state,
        runtime,
        unit,
        unit.plot,
        projected.then_some(actor),
    );
    if (dist == 0 && def.domain != Domain::Air) || dist > max_range {
        return Err(CombatError::OutOfRange);
    }

    if mode == AttackMode::Melee
        && !crate::movement::melee_approach(
            rules,
            state,
            player,
            unit,
            target_plot,
            approach == Approach::Landed,
        )
    {
        return Err(CombatError::CannotAttack);
    }
    if matches!(mode, AttackMode::Ranged | AttackMode::Bombard)
        && def.domain != Domain::Air
        && ((unit.embarked && !def.flags.fights_embarked)
            // Only test the live origin. A projected stop has already
            // passed stacking or will be vacated for a swap.
            || (state.units().get(unit.id).is_some_and(|u| u.plot == unit.plot)
                && crate::movement::orders::crowded(rules, state, runtime, unit))
            || max_range <= 2
                && !crate::visibility::clear_shot(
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

    let target = if mode == AttackMode::Theological {
        theology::target(rules, state, runtime, actor, target_plot, Some(unit))
    } else if priority {
        priority::target(rules, state, runtime, unit, target_plot)
    } else if def.domain == Domain::Air {
        air::target(rules, state, runtime, unit, target_plot)
    } else {
        resolve_target_on_plot(rules, state, runtime, actor, mode, target_plot)
    }
    .ok_or(CombatError::NoValidTarget)?;

    if mode == AttackMode::Melee
        && let CombatTarget::Unit(id) = target
    {
        let defender = state.units().get(id).unwrap();
        if (def.domain == Domain::Land && defender.embarked)
            || (def.domain != rules.unit(defender.kind).domain && !defender.embarked)
        {
            return Err(CombatError::NoValidTarget);
        }
    }

    if mode == AttackMode::Theological
        && let CombatTarget::Unit(id) = target
        && (unit.religion.is_none()
            || unit.embarked && state.units().get(id).unwrap().embarked
            || crate::movement::religious_approach(rules, state, unit, target_plot).is_none())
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
        priority,
        defense: if def.domain == Domain::Air && !priority {
            air::choose_defense(
                rules,
                state,
                runtime,
                CombatTarget::Unit(unit.id),
                target_plot,
                Some(target),
            )
        } else {
            Default::default()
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
    simulate(rules, state, runtime, plan, || COMBAT_FORECAST_ROLL).0
}

fn simulate(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    plan: AttackPlan,
    roll: impl FnMut() -> i32,
) -> (CombatForecast, air::Exchange) {
    if !plan.priority
        && rules
            .unit(state.units().get(plan.attacker).unwrap().kind)
            .domain
            == Domain::Air
    {
        return air::simulate(rules, state, runtime, plan, roll);
    }
    if matches!(
        plan.target,
        CombatTarget::City(_) | CombatTarget::District(_)
    ) {
        return district::simulate(rules, state, runtime, plan, roll);
    }
    (
        simulate_units(
            rules,
            state,
            runtime,
            plan,
            roll,
            strength::StrengthRole::Primary,
        ),
        Default::default(),
    )
}

/// Reverse tactical exchange at an observed prospective firing position.
/// Use arrival fortification and embarkation without changing either unit.
pub fn forecast_counter(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    plan: AttackPlan,
    observer: PlayerId,
) -> CombatForecast {
    simulate_units(
        rules,
        state,
        runtime,
        plan,
        || COMBAT_FORECAST_ROLL,
        strength::StrengthRole::Projected(observer),
    )
}

fn simulate_units(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    plan: AttackPlan,
    mut roll: impl FnMut() -> i32,
    role: strength::StrengthRole,
) -> CombatForecast {
    let CombatTarget::Unit(def_id) = plan.target else {
        unreachable!()
    };
    let attacker = state.units().get(plan.attacker).unwrap();
    let attack = strength::unit_strength_q8(
        rules,
        state,
        runtime,
        plan.attacker,
        true,
        plan.mode,
        Some(plan.target),
        attacker.plot,
        plan.target_plot,
        role,
    );
    let atk_str = (attack + 128) >> 8;

    let defender = state.units().get(def_id).unwrap();
    let def_def = rules.unit(defender.kind);
    // A civilian capture has no damage exchange. A support target has
    // zero base strength, so only its retaliation draws a combat roll.
    let retaliates = !role.defender_embarked(rules, state, defender, plan.target_plot)
        || def_def.flags.fights_embarked;
    if plan.priority || !def_def.is_combat() && plan.mode != AttackMode::Theological {
        if !plan.priority && def_def.formation == c6_rules::FormationClass::Support && retaliates {
            roll();
        }
        return CombatForecast {
            capture: None,
            pillaged: false,
            attacker_strength: atk_str,
            defender_strength: 0,
            defender_damage: if plan.priority {
                CIVILIAN_DAMAGE
            } else {
                defender.hp as i32
            },
            attacker_damage: 0,
            wall_damage: 0,
        };
    }
    let defense = strength::unit_strength_q8(
        rules,
        state,
        runtime,
        def_id,
        false,
        plan.mode,
        Some(CombatTarget::Unit(plan.attacker)),
        attacker.plot,
        plan.target_plot,
        role,
    );
    let def_str = (defense + 128) >> 8;
    let mut def_dmg = damage::damage_q8(attack, defense, roll(), i32::from(Unit::MAX_HP), 0);
    let mut atk_dmg =
        if plan.mode == AttackMode::Theological || (plan.mode == AttackMode::Melee && retaliates) {
            damage::damage_q8(defense, attack, roll(), i32::from(Unit::MAX_HP), 0)
        } else {
            0
        };
    // XP2 previews lethal damage before breaking a simultaneous knockout.
    let capture = if def_dmg >= i32::from(defender.hp) {
        capture::preview(rules, state, attacker, defender)
    } else {
        None
    };
    if matches!(plan.mode, AttackMode::Melee | AttackMode::Theological) {
        conquest::resolve_lethal(attacker.hp, defender.hp, &mut atk_dmg, &mut def_dmg);
    }
    CombatForecast {
        capture,
        pillaged: false,
        attacker_strength: atk_str,
        defender_strength: def_str,
        defender_damage: def_dmg,
        attacker_damage: atk_dmg,
        wall_damage: 0,
    }
}

fn spend_attack(rules: &CompiledRules, world: &mut WorldMut<'_>, attacker: UnitId) {
    // Spend attacker's attack & movement.
    let unit = world.state().units().get(attacker).unwrap();
    let move_after = modifiers::has_ability(
        rules,
        world.state(),
        unit,
        c6_rules::RuleFlag::MoveAfterAttack,
    );
    let eligible = crate::engine::healing::after_action(rules, world.state(), unit);
    world.edit_unit(attacker, |u| {
        u.eligible_to_heal = eligible;
        u.attacks_remaining = u.attacks_remaining.saturating_sub(1);
        u.acted_this_turn = true;
        u.standing_order = StandingOrder::None;
    });
    if !move_after
        && world
            .state()
            .units()
            .get(attacker)
            .unwrap()
            .attacks_remaining
            == 0
    {
        for id in world.state().escort_group(attacker).members() {
            // Formation::FinishMoves marks the group moved without
            // spending the other members' attacks or healing eligibility.
            world.edit_unit(id, |u| {
                u.movement = MovementPoints::ZERO;
                u.has_moved = true;
            });
        }
    }
}

pub fn apply_unit_attack(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    plan: AttackPlan,
) -> CombatOutcome {
    let is_air = !plan.priority
        && rules
            .unit(world.state().units().get(plan.attacker).unwrap().kind)
            .domain
            == Domain::Air;
    let mut rng = world.state().rng().gameplay;
    let (mut nums, exchange) = simulate(rules, world.state(), runtime, plan, || {
        rng.below(COMBAT_MAX_EXTRA_DAMAGE) as i32
    });
    *world.gameplay_rng() = rng;
    let (atk_xp, def_xp) = experience::primary(rules, world.state(), plan, &nums, &exchange);
    // RangedAttackInto forfeits stealth after generating results. Priority
    // targets, air strikes and melee use different entry points. A recon
    // unit can still earn Camouflage after firing with Guerrilla.
    if !plan.priority && !is_air && matches!(plan.mode, AttackMode::Ranged | AttackMode::Bombard) {
        let u = world.state().units().get(plan.attacker).unwrap();
        let def = rules.unit(u.kind);
        if def.flags.concealed
            || def.promotion_class == UnitClass::Recon
            || modifiers::has_ability(rules, world.state(), u, c6_rules::RuleFlag::Concealed)
        {
            world.edit_unit_grants(plan.attacker, |g| g.concealment_forfeited = true);
        }
    }
    exchange.apply_support(
        rules,
        world,
        plan.attacker,
        plan.defense.interceptor,
        plan.target_plot,
    );
    let attacker_owner = world.state().units().get(plan.attacker).unwrap().owner;
    let weariness = crate::diplomacy::weariness::Battle::unit(world.state(), attacker_owner, plan);
    let opponent = match plan.target {
        CombatTarget::Unit(id) => world.state().units().get(id).map(|u| u.owner),
        CombatTarget::City(id) => world.state().cities().get(id).map(|c| c.owner),
        CombatTarget::District(id) => world
            .state()
            .districts()
            .get(id)
            .and_then(|d| world.state().cities().get(d.city))
            .map(|c| c.owner),
        // An air pillage sets the location but has no defending combat member.
        CombatTarget::Location(_) => None,
    };
    let mut advance_won = false;
    let mut combat_prize = false;
    let advance = advance::Advance::new(rules, world.state(), runtime, plan);
    // XP and ordinary melee advance use the original strike. A fatal
    // blocked-retreat reroll is only lethal for post-combat effects.
    let primary_hit = nums.defender_damage;
    let retreat = retreat::prepare(rules, world, runtime, plan, &mut nums);
    let mut defender_killed = false;
    let mut attacker_killed = false;
    let mut city_captured = None;
    let mut victory = None;

    match plan.target {
        CombatTarget::Unit(def_id) => {
            if plan.mode == AttackMode::Melee
                && !rules
                    .unit(world.state().units().get(def_id).unwrap().kind)
                    .is_combat()
            {
                return advance::civilian(
                    rules,
                    world,
                    runtime,
                    plan,
                    def_id,
                    nums.attacker_strength,
                );
            }
            if let Some(defender) = world.state().units().get(def_id) {
                world.observe_armies(defender.owner, &[plan.attacker], false);
            }
            let s = world.state();
            let attacker = s.units().get(plan.attacker).unwrap();
            let defender = s.units().get(def_id).unwrap();
            let defeated = primary_hit >= i32::from(defender.hp);
            if !defeated && nums.defender_damage >= i32::from(defender.hp) {
                // Blocked retreat can turn a surviving hit into a capture.
                nums.capture = capture::preview(rules, s, attacker, defender);
            }
            let def_remaining_hp = {
                let mut rem = 0i16;

                world.edit_unit(def_id, |u| {
                    u.hp = u.hp.saturating_sub(nums.defender_damage as i16);

                    rem = u.hp;
                });
                rem
            };
            let atk_remaining_hp = {
                let mut rem = 0i16;
                world.edit_unit(plan.attacker, |u| {
                    // Clear the source defense before any winning advance
                    // applies the destination improvement's fortification.
                    u.fortified_turns = 0;
                    u.hp = u.hp.saturating_sub(nums.attacker_damage as i16);

                    rem = u.hp;
                });
                rem
            };
            experience::award(
                rules,
                world,
                def_id,
                def_xp,
                Some(attacker_owner),
                plan.target_plot,
            );
            experience::award(
                rules,
                world,
                plan.attacker,
                atk_xp,
                opponent,
                plan.target_plot,
            );

            if atk_remaining_hp <= 0 {
                history::loss(rules, world, plan.attacker, opponent.unwrap());
            } else if def_remaining_hp <= 0 {
                history::loss(rules, world, def_id, attacker_owner);
            }
            if def_remaining_hp <= 0 {
                // The history signal reads the primary combat result, while
                // quests read the death flag even after blocked pushback.
                if defeated {
                    let s = world.state();
                    victory = Some(crate::progression::ages::military::Victory::new(
                        s.units().get(plan.attacker).unwrap(),
                        s.units().get(def_id).unwrap(),
                    ));
                }
                crate::progression::boosts::kill(
                    rules,
                    world,
                    attacker_owner,
                    Some(plan.attacker),
                    Some(def_id),
                    true,
                );
            }
            if atk_remaining_hp <= 0
                && let Some(owner) = opponent
            {
                crate::progression::boosts::kill(
                    rules,
                    world,
                    owner,
                    Some(def_id),
                    Some(plan.attacker),
                    false,
                );
            }
            if def_remaining_hp <= 0 {
                crate::world::barbarians::combat_loss(rules, world, plan.attacker, def_id);
            } else if atk_remaining_hp <= 0 {
                crate::world::barbarians::combat_loss(
                    rules,
                    world,
                    exchange.support_kill.unwrap_or(def_id),
                    plan.attacker,
                );
            }
            // Post-combat strength rewards use the primary combat pair, even
            // when the lethal damage came from an interceptor.
            if plan.mode == AttackMode::Theological && atk_remaining_hp > 0 {
                theology::approach(rules, world, runtime, plan.attacker, def_id);
            }
            if atk_remaining_hp <= 0 {
                theology::victory(rules, world, def_id, plan.attacker, plan.mode);
                experience::kill_points(rules, world, def_id, plan.attacker);
            } else if def_remaining_hp <= 0 {
                theology::victory(rules, world, plan.attacker, def_id, plan.mode);
                experience::kill_points(rules, world, plan.attacker, def_id);
            }
            if plan.mode != AttackMode::Theological {
                if def_remaining_hp <= 0 && atk_remaining_hp > 0 {
                    crate::traits::kill(rules, world, plan.attacker, def_id);
                } else if atk_remaining_hp <= 0 && (def_remaining_hp > 0 || is_air) {
                    crate::traits::kill(rules, world, def_id, plan.attacker);
                }
            }
            // Eras credits the primary defender, including when support
            // fire delivered the lethal hit.
            if atk_remaining_hp <= 0
                && let Some(owner) = opponent
            {
                crate::progression::ages::quests::kill(
                    rules,
                    world,
                    owner,
                    Some(plan.attacker),
                    plan.attacker,
                );
            }
            advance_won = defeated;
            if def_remaining_hp <= 0 {
                crate::progression::ages::quests::kill(
                    rules,
                    world,
                    attacker_owner,
                    Some(plan.attacker),
                    def_id,
                );
                if let Some(kind) = capture::roll(rules, world, plan.attacker, def_id, nums.capture)
                {
                    let placed = crate::movement::capture::convert(
                        rules,
                        world,
                        plan.attacker,
                        def_id,
                        kind,
                    );
                    // A captured combat unit occupies the destination before
                    // advance. A Builder conversion leaves room for the winner.
                    combat_prize = placed.is_some() && rules.unit(kind).is_combat();
                } else {
                    crate::lifecycle::destroy_unit(rules, world, def_id);
                }
                defender_killed = true;
            } else {
                crate::movement::orders::attacked(world, def_id);
            }
            if atk_remaining_hp <= 0 {
                if let Some(defender) = opponent {
                    world.record_contact(defender, plan.attacker)
                }
                world.delay_unit_death(plan.attacker);
                attacker_killed = true;
            }
        }
        CombatTarget::City(_) | CombatTarget::District(_) | CombatTarget::Location(_) => {
            let owner = world.state().board().owner(plan.target_plot);
            match plan.target {
                CombatTarget::City(_) | CombatTarget::District(_) => {
                    district::apply(world, plan.target, &nums)
                }
                CombatTarget::Location(plot) if nums.pillaged => {
                    air::pillage(rules, world, plan.attacker, plot)
                }
                _ => {}
            }
            let mut atk_hp_after = 0i16;
            world.edit_unit(plan.attacker, |u| {
                u.fortified_turns = 0;
                u.hp = u.hp.saturating_sub(nums.attacker_damage as i16);

                atk_hp_after = u.hp;
            });
            // XP2 melee district resolution shares only the district's zero award.
            // A successful location pillage shares XP only with a plot owner.
            // An airstrip outside borders can have a builder but no owner.
            let share_with = owner.filter(|_| {
                plan.mode != AttackMode::Melee
                    && (!matches!(plan.target, CombatTarget::Location(_)) || nums.pillaged)
            });
            experience::award(
                rules,
                world,
                plan.attacker,
                atk_xp,
                share_with,
                plan.target_plot,
            );
            let defeated = match plan.target {
                CombatTarget::City(id) => world.state().cities().get(id).is_some_and(|c| c.hp <= 0),
                CombatTarget::District(id) => {
                    world.state().districts().get(id).is_some_and(|d| d.hp <= 0)
                }
                _ => false,
            };
            if defeated {
                crate::progression::boosts::kill(
                    rules,
                    world,
                    attacker_owner,
                    Some(plan.attacker),
                    None,
                    true,
                );
            }
            if atk_hp_after <= 0 {
                if let Some(owner) = opponent {
                    history::loss(rules, world, plan.attacker, owner);
                    crate::progression::boosts::kill(
                        rules,
                        world,
                        owner,
                        None,
                        Some(plan.attacker),
                        false,
                    );
                }
                if let Some(owner) = opponent {
                    crate::progression::ages::quests::kill(
                        rules,
                        world,
                        owner,
                        Some(plan.attacker),
                        plan.attacker,
                    );
                }
                world.delay_unit_death(plan.attacker);
                attacker_killed = true;
            }
            if nums.pillaged
                && !attacker_killed
                && let CombatTarget::District(id) = plan.target
            {
                conquest::take_district(rules, world, runtime, plan.attacker, id);
                advance_won = true;
            }
            if plan.mode == AttackMode::Melee
                && !attacker_killed
                && let CombatTarget::City(city_id) = plan.target
                && world.state().cities().get(city_id).unwrap().hp <= 0
            {
                city_captured = conquest::take_city(rules, world, runtime, plan.attacker, city_id);
                advance_won = city_captured.is_some()
                    || rules
                        .unit(world.state().units().get(plan.attacker).unwrap().kind)
                        .domain
                        != Domain::Sea;
            }
            // Free Cities receives OnCombatOccurred after melee resolution.
            // A captured city has already disbanded its force. A surviving
            // city can retaliate even if the attacking unit died.
            if !matches!(plan.target, CombatTarget::Location(_)) {
                world.record_aggressor(plan.target_plot, attacker_owner);
            }
            // The old city's destruction signal runs before OnCombatOccurred.
            // A transfer or razing has already invalidated its observations.
            if !attacker_killed {
                let city = match plan.target {
                    CombatTarget::City(id) => Some(id),
                    CombatTarget::District(id) => world.state().districts().get(id).map(|d| d.city),
                    _ => None,
                };
                if let Some(city) = city {
                    world.record_district_attack(attacker_owner, city, defeated);
                }
            }
        }
    }

    let claimed_village = advance.resolve(rules, world, runtime, advance_won, combat_prize);
    if !attacker_killed {
        spend_attack(rules, world, plan.attacker);
        // ResolveAirUnitVsUnitCombat finishes movement even with a
        // spare attack. District and location missions use normal spending.
        if plan.priority || is_air && matches!(plan.target, CombatTarget::Unit(_)) {
            world.edit_unit(plan.attacker, |u| u.movement = MovementPoints::ZERO);
        }
        if let Some((defender, to)) = retreat {
            retreat::resolve(rules, world, runtime, plan, defender, to);
        }
    }
    if let Some(victory) = victory {
        victory.record(rules, world, plan.attacker);
    }
    if let Some(defender) = opponent {
        if !attacker_killed && matches!(plan.target, CombatTarget::Unit(_)) {
            world.record_contact(defender, plan.attacker)
        }
        if defender_killed || matches!(plan.target, CombatTarget::City(_)) {
            crate::diplomacy::congress::emergency::hostile::combat(world, attacker_owner, defender);
        }
        crate::progression::archaeology::battle(
            world,
            attacker_owner,
            defender,
            plan.target_plot,
            attacker_killed || defender_killed,
        );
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
        claimed_village,
        city_captured,
    }
}
