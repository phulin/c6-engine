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
pub(crate) use experience::joint_war;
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

use crate::WorldMut;
use crate::modifiers::{self, CombatEvalFacts, Evaluation};
use crate::state::{GameState, Unit, UnitOrders};
use c6_core::{CityId, EntityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, Channel, CompiledRules, Domain, TargetKind, UnitClass};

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
pub(crate) use district::{garrison, outer_hp as district_outer_hp, target as district_target};
pub(crate) mod efficiency;
pub use damage::compute_damage;
pub use efficiency::against as neutral_efficiency;

mod strength;
pub use strength::city_strike_strength;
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
    state: &crate::state::GameState,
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
        return theology::target(state, actor, plot, None);
    }
    if let Some(target) = district::target(state, actor, plot) {
        return Some(target);
    }
    best_target(state, actor, plot, mode == AttackMode::Melee, false)
}

/// Targets::Update collects the strongest visible military unit before
/// lower-priority layers. Ground orders subsequently exclude aircraft.
pub fn field_target(
    state: &crate::state::GameState,
    actor: PlayerId,
    plot: PlotId,
) -> Option<CombatTarget> {
    if plot.index() >= state.board().plot_count()
        || !state.players().get(actor)?.visible.contains(plot.index())
    {
        return None;
    }
    district::target(state, actor, plot).or_else(|| best_target(state, actor, plot, false, true))
}

// GetTerrainBonus checks the edge of the defending plot facing the
// attacker. A tunnel attack can cross it without starting adjacent.
fn river_defense(s: &GameState, defender: PlotId, attacker: PlotId) -> bool {
    let board = s.board();
    board
        .geometry()
        .direction_to(defender, attacker)
        .is_some_and(|dir| board.has_river_edge(defender, dir))
}

pub(crate) fn enemy_at(s: &GameState, mover: &Unit, plot: PlotId) -> bool {
    if plot.index() >= s.board().plot_count() {
        return false;
    }
    let layer = s.rules().unit(mover.kind).layer_mask();
    district::target(s, mover.owner, plot).is_some()
        || s.units_at(plot).any(|id| {
            s.units().get(id).is_some_and(|u| {
                let def = s.rules().unit(u.kind);
                u.hp > 0
                    && def.layer_mask() == layer
                    && def.is_combat()
                    && s.is_at_war(mover.owner, u.owner)
                    && (def.domain != Domain::Air
                        || s.flight(id).is_some_and(|f| f.patrol.is_some()))
            })
        })
}

fn best_target(
    state: &crate::state::GameState,
    actor: PlayerId,
    plot: PlotId,
    noncombat: bool,
    include_air: bool,
) -> Option<CombatTarget> {
    let rules = state.rules();

    let observer = state.players().get(actor)?;
    // GetCombat(false) determines priority. Equal ratings keep the
    // first defender in the location layer's arrival order.
    state
        .units_at(plot)
        .filter_map(|id| state.units().get(id))
        .filter(|u| {
            let def = rules.unit(u.kind);
            u.hp > 0
                && def.on_primary_layer()
                && (include_air || def.domain != Domain::Air)
                && (def.is_combat() || noncombat)
                && state.is_at_war(actor, u.owner)
                && crate::visibility::sees_unit(state, observer, u)
        })
        .min_by_key(|u| std::cmp::Reverse(air::combat_base(state, u)))
        .map(|u| CombatTarget::Unit(u.id))
}

mod readiness;
pub use readiness::{can_attack_after_moving, plot_order};
pub(crate) use readiness::{check_action, check_attack_readiness, ready_at};

// XP2 Unit::Instance::GetMaxNumAttacks applies COMBAT_MAX_NUM_ATTACKS
// even to civilians. Attack mode support independently gates every attack.
pub(crate) const BASE_ATTACKS: u8 = 1;

pub fn attacks_per_turn(state: &GameState, u: &Unit) -> u8 {
    (i32::from(BASE_ATTACKS) + modifiers::unit_bonus(state, u, Channel::ExtraAttacks)).clamp(0, 255)
        as u8
}

pub fn prepare_unit_attack(
    state: &crate::state::GameState,
    actor: PlayerId,
    attacker_id: UnitId,
    mode: AttackMode,
    target_plot: PlotId,
) -> Result<AttackPlan, CombatError> {
    let unit = state
        .units()
        .get(attacker_id)
        .ok_or(CombatError::UnknownUnit)?;
    prepare_attack_from(state, actor, unit, mode, target_plot, Approach::Formation)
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
    state: &crate::state::GameState,
    actor: PlayerId,
    unit: &Unit,
    mode: AttackMode,
    target_plot: PlotId,
    approach: Approach,
) -> Result<AttackPlan, CombatError> {
    let rules = state.rules();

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
                && !ready_at(state, unit, mode, crate::movement::NavView::Actual)
        {
            return Err(CombatError::CannotAttack);
        }
    } else if projected {
        check_action(rules, unit, mode)?;
        if !ready_at(state, unit, mode, crate::movement::NavView::Observed(actor)) {
            return Err(CombatError::CannotAttack);
        }
    } else {
        check_attack_readiness(state, unit, mode)?;
    }
    let def = rules.unit(unit.kind);
    let player = state.players().get(actor).ok_or(CombatError::UnknownUnit)?;
    if target_plot.index() >= state.board().plot_count()
        || !player.visible.contains(target_plot.index())
    {
        return Err(CombatError::NotVisible);
    }
    let dist = state.board().geometry().distance(unit.plot, target_plot);
    let max_range =
        Reach::new(state, unit, mode).at(state, unit, unit.plot, projected.then_some(actor));
    // MoveTo tests the first path node for combat, including the other
    // end of a mountain tunnel (Windows 56, 1789301).
    if dist == 0 && def.domain != Domain::Air
        || dist > max_range
            && !(matches!(mode, AttackMode::Melee | AttackMode::Theological)
                && crate::movement::infrastructure::connected(state, unit.plot, target_plot))
    {
        return Err(CombatError::OutOfRange);
    }

    if mode == AttackMode::Melee
        && !crate::movement::melee_approach(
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
                && crate::movement::orders::crowded(state, unit))
            || max_range <= 2
                && !crate::visibility::clear_shot(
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
        theology::target(state, actor, target_plot, Some(unit))
    } else if priority {
        priority::target(state, unit, target_plot)
    } else if def.domain == Domain::Air {
        air::target(state, unit, target_plot)
    } else {
        resolve_target_on_plot(state, actor, mode, target_plot)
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
            || crate::movement::religious_approach(state, unit, target_plot).is_none())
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
                state,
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
pub fn forecast_attack(state: &crate::state::GameState, plan: AttackPlan) -> CombatForecast {
    simulate(state, plan, || COMBAT_FORECAST_ROLL).0
}

fn simulate(
    state: &crate::state::GameState,
    plan: AttackPlan,
    roll: impl FnMut() -> i32,
) -> (CombatForecast, air::Exchange) {
    if !plan.priority
        && state
            .rules()
            .unit(state.units().get(plan.attacker).unwrap().kind)
            .domain
            == Domain::Air
    {
        return air::simulate(state, plan, roll);
    }
    if matches!(
        plan.target,
        CombatTarget::City(_) | CombatTarget::District(_)
    ) {
        return district::simulate(state, plan, roll);
    }
    (
        simulate_units(state, plan, roll, strength::StrengthRole::Primary),
        Default::default(),
    )
}

/// Reverse tactical exchange at an observed prospective firing position.
/// Terrain follows the candidate tile. Unit attributes remain live.
pub fn forecast_counter(
    state: &crate::state::GameState,
    plan: AttackPlan,
    observer: PlayerId,
) -> CombatForecast {
    simulate_units(
        state,
        plan,
        || COMBAT_FORECAST_ROLL,
        strength::StrengthRole::Projected(observer),
    )
}

fn simulate_units(
    state: &crate::state::GameState,
    plan: AttackPlan,
    mut roll: impl FnMut() -> i32,
    role: strength::StrengthRole,
) -> CombatForecast {
    let rules = state.rules();

    let CombatTarget::Unit(def_id) = plan.target else {
        unreachable!()
    };
    let attacker = state.units().get(plan.attacker).unwrap();
    let attack = strength::unit_strength_q8(
        state,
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
    let retaliates = !defender.embarked || def_def.flags.fights_embarked;
    let support = def_def.formation == c6_rules::FormationClass::Support && !def_def.is_combat();
    if plan.priority || !support && !def_def.is_combat() && plan.mode != AttackMode::Theological {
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
        state,
        def_id,
        false,
        plan.mode,
        Some(CombatTarget::Unit(plan.attacker)),
        attacker.plot,
        plan.target_plot,
        role,
    );
    let def_str = (defense + 128) >> 8;
    // CalculateUnitVsUnitDamage has a no-draw branch for zero strength.
    // Melee alone overrides the damage dealt to support after the exchange.
    let mut strike = |from, to| {
        if to == 0 {
            CIVILIAN_DAMAGE
        } else {
            damage::damage_q8(from, to, roll(), i32::from(Unit::MAX_HP), 0)
        }
    };
    let mut def_dmg = strike(attack, defense);
    let mut atk_dmg =
        if plan.mode == AttackMode::Theological || plan.mode == AttackMode::Melee && retaliates {
            strike(defense, attack)
        } else {
            0
        };
    if support && plan.mode == AttackMode::Melee {
        def_dmg = i32::from(Unit::MAX_HP);
    }
    // XP2 previews lethal damage before breaking a simultaneous knockout.
    let capture = if def_dmg >= i32::from(defender.hp) {
        capture::preview(state, attacker, defender)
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

fn spend_attack(world: &mut WorldMut<'_>, attacker: UnitId) {
    // Spend attacker's attack & movement.
    let unit = world.state().units().get(attacker).unwrap();
    let move_after =
        modifiers::has_ability(world.state(), unit, c6_rules::RuleFlag::MoveAfterAttack);
    let eligible = crate::engine::healing::after_action(world.state(), unit);
    world.set_unit_eligible_to_heal(attacker, eligible);
    world.set_unit_attacks_remaining(
        attacker,
        world.unit(attacker).attacks_remaining.saturating_sub(1),
    );
    world.set_unit_acted(attacker, true);
    world.set_unit_orders(attacker, UnitOrders::IDLE);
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
            world.set_unit_movement(id, MovementPoints::ZERO);
            world.set_unit_has_moved(id, true);
        }
    }
}

pub fn apply_unit_attack(world: &mut WorldMut<'_>, plan: AttackPlan) -> CombatOutcome {
    let rules = world.rules();
    let is_air = !plan.priority
        && rules
            .unit(world.state().units().get(plan.attacker).unwrap().kind)
            .domain
            == Domain::Air;
    let mut rng = world.state().rng().gameplay;
    let (mut nums, exchange) = simulate(world.state(), plan, || {
        rng.below(COMBAT_MAX_EXTRA_DAMAGE) as i32
    });
    world.set_gameplay_rng(rng);
    let (atk_xp, def_xp) = experience::primary(world.state(), plan, &nums, &exchange);
    // RangedAttackInto forfeits stealth after generating results. Priority
    // targets, air strikes and melee use different entry points. A recon
    // unit can still earn Camouflage after firing with Guerrilla.
    if !plan.priority && !is_air && matches!(plan.mode, AttackMode::Ranged | AttackMode::Bombard) {
        let u = world.state().units().get(plan.attacker).unwrap();
        let def = rules.unit(u.kind);
        if def.flags.concealed
            || def.promotion_class == UnitClass::Recon
            || modifiers::has_ability(world.state(), u, c6_rules::RuleFlag::Concealed)
        {
            world.set_unit_concealment_forfeited(plan.attacker, true);
        }
    }
    exchange.apply_support(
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
    let mut melee_victim = None;
    let mut combat_prize = false;
    let mut spent = false;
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
                return advance::civilian(world, plan, def_id, nums.attacker_strength);
            }
            if let Some(defender) = world.state().units().get(def_id) {
                world.observe_armies(defender.owner, &[plan.attacker], false);
            }
            let def_remaining_hp = world.damage_unit(def_id, nums.defender_damage as i16);
            // Clear the source defense before any winning advance applies
            // the destination improvement's fortification.
            world.set_unit_fortified_turns(plan.attacker, 0);
            let atk_remaining_hp = world.damage_unit(plan.attacker, nums.attacker_damage as i16);
            let defeated = def_remaining_hp <= 0;
            experience::change(world, def_id, def_xp);
            experience::change(world, plan.attacker, atk_xp);
            experience::share(
                world,
                def_id,
                def_xp,
                Some(attacker_owner),
                plan.target_plot,
            );
            experience::share(world, plan.attacker, atk_xp, opponent, plan.target_plot);

            // A forced retreat happens after the primary exchange and
            // movement charge. Its damage cannot trigger a capture roll.
            let def_remaining_hp = if !defeated
                && atk_remaining_hp > 0
                && plan.mode == AttackMode::Melee
                && rules
                    .unit(world.unit(plan.attacker).kind)
                    .flags
                    .force_retreat
            {
                advance::resolve(world, plan, false, false);
                spend_attack(world, plan.attacker);
                spent = true;
                retreat::resolve(world, plan, def_id, &mut nums);
                world.unit(def_id).hp
            } else {
                def_remaining_hp
            };
            if atk_remaining_hp <= 0 {
                history::loss(world, plan.attacker, opponent.unwrap());
            } else if def_remaining_hp <= 0 {
                history::loss(world, def_id, attacker_owner);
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
                    world,
                    owner,
                    Some(def_id),
                    Some(plan.attacker),
                    false,
                );
            }
            if def_remaining_hp <= 0 {
                crate::world::barbarians::combat_loss(world, plan.attacker, def_id);
            } else if atk_remaining_hp <= 0 {
                crate::world::barbarians::combat_loss(world, def_id, plan.attacker);
            }
            // Post-combat strength rewards use the primary combat pair, even
            // when the lethal damage came from an interceptor.
            if plan.mode == AttackMode::Theological && atk_remaining_hp > 0 {
                theology::approach(world, plan.attacker, def_id);
            }
            if atk_remaining_hp <= 0 {
                let loser = *world.unit(plan.attacker);
                theology::victory(world, def_id, loser, plan.mode);
                experience::victory_loyalty(world, def_id, loser.owner);
                experience::kill_points(world, def_id, plan.attacker);
            } else if def_remaining_hp <= 0 {
                let loser = *world.unit(def_id);
                if plan.mode == AttackMode::Melee {
                    melee_victim = Some(loser);
                } else {
                    theology::victory(world, plan.attacker, loser, plan.mode);
                    experience::victory_loyalty(world, plan.attacker, loser.owner);
                }
                experience::kill_points(world, plan.attacker, def_id);
            }
            if plan.mode != AttackMode::Theological {
                if def_remaining_hp <= 0 && atk_remaining_hp > 0 {
                    crate::traits::kill(world, plan.attacker, def_id, plan.target_plot);
                } else if atk_remaining_hp <= 0 && (def_remaining_hp > 0 || is_air) {
                    crate::traits::kill(world, def_id, plan.attacker, plan.target_plot);
                }
            }
            // Eras credits the primary defender, including when support
            // fire delivered the lethal hit.
            if atk_remaining_hp <= 0
                && let Some(owner) = opponent
            {
                crate::progression::ages::quests::kill(
                    world,
                    owner,
                    Some(plan.attacker),
                    plan.attacker,
                );
            }
            // Another combatant, even on the air layer, prevents entry.
            advance_won = defeated
                && plan.mode == AttackMode::Melee
                && !world
                    .state()
                    .units_at(plan.target_plot)
                    .filter(|&id| id != def_id)
                    .filter_map(|id| world.state().units().get(id))
                    .any(|u| u.hp > 0 && rules.unit(u.kind).is_combat());
            if def_remaining_hp <= 0 {
                crate::progression::ages::quests::kill(
                    world,
                    attacker_owner,
                    Some(plan.attacker),
                    def_id,
                );
                if let Some(kind) = capture::roll(world, plan.attacker, def_id, nums.capture) {
                    let placed =
                        crate::movement::capture::convert(world, plan.attacker, def_id, kind);
                    // A captured combat unit occupies the destination before
                    // advance. A Builder conversion leaves room for the winner.
                    combat_prize = placed.is_some() && rules.unit(kind).is_combat();
                } else {
                    crate::lifecycle::destroy_unit(world, def_id);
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
                    air::pillage(world, plan.attacker, plot)
                }
                _ => {}
            }
            world.set_unit_fortified_turns(plan.attacker, 0);
            let atk_hp_after = world.damage_unit(plan.attacker, nums.attacker_damage as i16);
            // XP2 melee district resolution shares only the district's zero award.
            // A successful location pillage shares XP only with a plot owner.
            // An airstrip outside borders can have a builder but no owner.
            let share_with = owner.filter(|_| {
                plan.mode != AttackMode::Melee
                    && (!matches!(plan.target, CombatTarget::Location(_)) || nums.pillaged)
            });
            experience::award(world, plan.attacker, atk_xp, share_with, plan.target_plot);
            let defeated = match plan.target {
                CombatTarget::City(id) => world.state().cities().get(id).is_some_and(|c| c.hp <= 0),
                CombatTarget::District(id) => {
                    world.state().districts().get(id).is_some_and(|d| d.hp <= 0)
                }
                _ => false,
            };
            if defeated {
                crate::progression::boosts::kill(
                    world,
                    attacker_owner,
                    Some(plan.attacker),
                    None,
                    true,
                );
            }
            if atk_hp_after <= 0 {
                if let Some(owner) = opponent {
                    history::loss(world, plan.attacker, owner);
                    crate::progression::boosts::kill(
                        world,
                        owner,
                        None,
                        Some(plan.attacker),
                        false,
                    );
                }
                if let Some(owner) = opponent {
                    crate::progression::ages::quests::kill(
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
                conquest::take_district(world, plan.attacker, id);
                advance_won = true;
            }
            if plan.mode == AttackMode::Melee
                && !attacker_killed
                && let CombatTarget::City(city_id) = plan.target
                && world.state().cities().get(city_id).unwrap().hp <= 0
            {
                city_captured = conquest::take_city(world, plan.attacker, city_id);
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

    if !attacker_killed && !spent {
        advance::resolve(world, plan, advance_won, combat_prize);
        if let Some(loser) = melee_victim {
            theology::victory(world, plan.attacker, loser, plan.mode);
            experience::victory_loyalty(world, plan.attacker, loser.owner);
        }
        spend_attack(world, plan.attacker);
        // ResolveAirUnitVsUnitCombat finishes movement even with a
        // spare attack. District and location missions use normal spending.
        if plan.priority || is_air && matches!(plan.target, CombatTarget::Unit(_)) {
            world.set_unit_movement(plan.attacker, MovementPoints::ZERO);
        }
    }
    if let Some(victory) = victory {
        victory.record(world, plan.attacker);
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
        battle.apply(world, attacker_killed, defender_killed);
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
