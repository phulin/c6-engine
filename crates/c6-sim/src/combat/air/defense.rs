//! XP2 chooses a primary defender first, then searches independently for
//! interceptor and AA support, in arrival order within each plot.
use super::*;
use crate::economy::actions::{self, PillageTarget};
use crate::{
    SimRuntime,
    combat::{CombatTarget, strength},
    modifiers::EvalContext,
};
use c6_core::EntityId;
use c6_rules::{AttackMode, FormationClass, MilitaryFormation, TargetKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Defense {
    pub interceptor: Option<UnitId>,
    pub anti_air: Option<UnitId>,
}

impl Defense {
    /// Support participates in the exchange even outside the attacker's sight.
    pub fn visible_to(
        self,
        rules: &CompiledRules,
        state: &GameState,
        observer: &crate::state::Player,
    ) -> Self {
        let visible = |id: &UnitId| {
            state
                .units()
                .get(*id)
                .is_some_and(|v| crate::visibility::sees_unit(rules, state, observer, v))
        };
        Self {
            interceptor: self.interceptor.filter(visible),
            anti_air: self.anti_air.filter(visible),
        }
    }
}

fn patrols<'a>(
    state: &'a GameState,
    runtime: &'a SimRuntime,
    plot: PlotId,
) -> impl Iterator<Item = &'a Unit> {
    runtime
        .units_at(plot)
        .filter(|&id| state.flight(id).is_some_and(|f| f.patrol.is_some()))
        .filter_map(|id| state.units().get(id))
}

pub(crate) fn combat_base(rules: &CompiledRules, state: &GameState, u: &Unit) -> i32 {
    let d = rules.unit(u.kind);
    let base = if u.embarked
        && !d.flags.fights_embarked
        && !matches!(
            d.formation,
            FormationClass::Civilian | FormationClass::Support
        ) {
        strength::embarked_strength(state, u)
    } else {
        i32::from(d.melee)
    };
    let base = base + strength::melee_base_bonus(rules, state, u.owner, d);
    if base == 0 {
        return 0;
    }
    base + strength::formation_bonus(u.formation) + strength::rank_modifier(rules, state, u)
}

pub(in crate::combat) fn target(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    attacker: &Unit,
    plot: PlotId,
) -> Option<CombatTarget> {
    if let Some(target) = crate::combat::district::target(rules, state, attacker.owner, plot) {
        return Some(target);
    }
    let observer = state.players().get(attacker.owner)?;
    let plane = rules.unit(attacker.kind);
    let bomber = plane.bombard > plane.ranged;
    let occupants = runtime
        .units_at(plot)
        .filter_map(|id| state.units().get(id))
        .filter(|u| crate::visibility::sees_unit(rules, state, observer, u))
        .filter(|u| u.owner != attacker.owner && u.hp > 0 && rules.unit(u.kind).on_primary_layer());
    // TestAirAttackInto tests the strongest visible occupant, including
    // civilians. Execution then excludes aircraft from a bomber's targets.
    let mut strongest = None;
    let mut primary = None;
    for u in occupants {
        let value = combat_base(rules, state, u);
        if strongest.is_none_or(|(v, _)| value > v) {
            strongest = Some((value, u));
        }
        if state.is_at_war(attacker.owner, u.owner)
            && (!bomber || rules.unit(u.kind).domain != Domain::Air)
            && primary.is_none_or(|(v, _)| value > v)
        {
            primary = Some((value, u.id));
        }
    }
    if let Some((_, best)) = strongest
        && (!state.is_at_war(attacker.owner, best.owner)
            || rules.unit(best.kind).formation == FormationClass::Civilian)
    {
        return None;
    }
    if let Some((_, id)) = primary {
        return Some(CombatTarget::Unit(id));
    }
    // Both stock bomber types can validate against aircraft. AirAttackInto
    // then omits them from direct fire, leaving a location exchange with
    // any interceptor and battery. Only the pillage requires a valid asset.
    (bomber && (strongest.is_some() || can_pillage(rules, state, attacker, plot, 0)))
        .then_some(CombatTarget::Location(plot))
}

pub(super) fn can_pillage(
    rules: &CompiledRules,
    state: &GameState,
    attacker: &Unit,
    plot: PlotId,
    incoming: i32,
) -> bool {
    if i32::from(attacker.hp) - incoming < required_hp(rules, state, attacker) {
        return false;
    }
    let board = state.board();
    let enemy = board
        .owner(plot)
        .is_some_and(|owner| state.is_at_war(attacker.owner, owner));
    let district = board
        .district(plot)
        .and_then(|id| state.districts().get(id));
    // A military engineer can build an airstrip outside national borders.
    // CanAirPillage tests the improvement owner separately from plot ownership.
    let improved = board.owner(plot) != Some(attacker.owner)
        && board
            .improvement_owner(plot)
            .is_some_and(|owner| state.is_at_war(attacker.owner, owner))
        && board.improvement(plot).is_some()
        && !board.is_improvement_pillaged(plot)
        && (board.is_passable_land(plot) || board.is_navigable_water(plot));
    let built = enemy && district.is_some_and(|d| d.completed) && board.wonder_site(plot).is_none();
    improved || built
}

pub(super) fn pillage_target(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
) -> Option<PillageTarget> {
    if state.board().improvement(plot).is_some() {
        return Some(PillageTarget::Improvement);
    }
    let id = state.board().district(plot)?;
    let d = state.districts().get(id)?;
    let c = state.cities().get(d.city)?;
    if let Some(kind) = actions::pillageable_building(rules, c, d) {
        return Some(PillageTarget::Building(d.city, kind));
    }
    (!d.pillaged && d.completed).then_some(PillageTarget::District(id))
}

// Air bombardment disables the asset without a ground pillager's plunder.
pub(in crate::combat) fn pillage(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    attacker: c6_core::UnitId,
    plot: PlotId,
) {
    if let Some(target) = pillage_target(rules, w.state(), plot) {
        actions::unit_pillage(rules, w, attacker, plot, target);
    }
}

pub(in crate::combat) fn choose_defense(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    source: CombatTarget,
    plot: PlotId,
    primary: Option<CombatTarget>,
) -> Defense {
    select(rules, state, runtime, source, plot, primary, None)
}

pub(in crate::combat) fn select(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    source: CombatTarget,
    plot: PlotId,
    primary: Option<CombatTarget>,
    projection: Option<Projection>,
) -> Defense {
    let (owner, origin, air) = match source {
        CombatTarget::Unit(id) => {
            let u = state.units().get(id).unwrap();
            (
                u.owner,
                position(rules, state, u),
                rules.unit(u.kind).domain == Domain::Air,
            )
        }
        CombatTarget::Location(_) | CombatTarget::District(_) => {
            unreachable!("invalid support source")
        }
        CombatTarget::City(id) => {
            let c = state.cities().get(id).unwrap();
            (c.owner, c.plot, false)
        }
    };
    let mut result = Defense::default();
    let mut best_air = i32::MIN;
    let mut best_aa = i32::MIN;
    // AirAttackInto uses NO_OPTIONS. Support excludes the attacker's owner
    // and primary defender, without a war, sight, moves or once/turn test.
    let eligible = |u: &Unit| {
        u.hp > 0
            && u.owner != owner
            && primary != Some(CombatTarget::Unit(u.id))
            && projection.is_none_or(|p| p.observes(rules, state, u))
    };
    let score = |u: &Unit| {
        strength::observed_strength_q8(
            rules,
            state,
            runtime,
            u.id,
            false,
            AttackMode::Ranged,
            Some(source),
            origin,
            plot,
            strength::StrengthRole::SupportComparison,
            projection,
        )
    };
    // GetBestAntiAir prefers the target hex, even to a stronger neighbor.
    // Test the arriving formation there, after any stationary occupants.
    let follows = |u: &Unit| projection.is_some_and(|p| p.follows(rules, state, u, plot));
    let neighbors = state.board().geometry().neighbors_raw(plot);
    let (mut center_air, mut center_aa) = (!air, false);
    for tile in std::iter::once(plot).chain(neighbors.into_iter().filter_map(PlotId::into_option)) {
        if !center_air {
            for u in patrols(state, runtime, tile) {
                let d = rules.unit(u.kind);
                if eligible(u) && d.domain == Domain::Air && d.is_combat() {
                    let value = score(u);
                    if value > best_air {
                        best_air = value;
                        result.interceptor = Some(u.id);
                    }
                }
            }
        }
        if center_aa {
            continue;
        }
        let arrivals = projection
            .filter(|_| tile == plot)
            .into_iter()
            .flat_map(|p| state.escort_group(p.primary).others(p.primary))
            .filter_map(|id| state.units().get(id))
            .filter(|u| follows(u));
        for u in runtime
            .units_at(tile)
            .filter_map(|id| state.units().get(id))
            .filter(|u| !follows(u))
            .chain(arrivals)
        {
            let d = rules.unit(u.kind);
            if d.anti_air == 0 || !eligible(u) {
                continue;
            }
            let embarked = projection.filter(|_| follows(u)).map_or(u.embarked, |p| {
                crate::movement::projected_embarked(rules, state, p.viewer, u, plot)
            });
            if !embarked || d.flags.fights_embarked || matches!(source, CombatTarget::City(_)) {
                let value = score(u);
                if value > best_aa {
                    best_aa = value;
                    result.anti_air = Some(u.id);
                }
            }
        }
        if tile == plot {
            center_air |= result.interceptor.is_some();
            center_aa = result.anti_air.is_some();
            if center_air && center_aa {
                break;
            }
        }
    }
    result
}

pub(in crate::combat) fn anti_air_strength(
    rules: &CompiledRules,
    state: &GameState,
    u: &Unit,
) -> i32 {
    i32::from(rules.unit(u.kind).anti_air)
        + modifiers::unit_bonus(rules, state, u, Channel::AntiAirStrength)
        + if u.formation == MilitaryFormation::Single {
            0
        } else {
            7
        }
}

pub(in crate::combat) fn support_bonus(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    defender: &Unit,
    plot: PlotId,
    projection: Option<Projection>,
) -> i32 {
    let air = rules.unit(defender.kind).domain == Domain::Air;
    let mut bonus = 0;
    if !air
        && projection.is_none_or(|p| {
            defender.owner == p.viewer
                || state
                    .players()
                    .get(p.viewer)
                    .unwrap()
                    .visible
                    .contains(plot.index())
        })
        && let Some(city) = state.board().city_owner(plot)
        && state
            .cities()
            .get(city)
            .is_some_and(|c| c.owner == defender.owner)
    {
        bonus = 256
            * modifiers::sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::AntiAirStrength,
                &EvalContext::for_city(defender.owner, city),
            );
    }
    let value = |u: &Unit| {
        if u.owner != defender.owner
            || u.id == defender.id
            || u.hp <= 0
            || projection.is_some_and(|p| {
                p.primary == u.id
                    || p.follows(rules, state, u, plot)
                    || !p.observes(rules, state, u)
            })
        {
            return 0;
        }
        5 * (256 - strength::damage_fraction_q8(i32::from(Unit::MAX_HP - u.hp)))
    };
    for tile in state
        .board()
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        if air {
            bonus += patrols(state, runtime, tile)
                .filter(|u| {
                    let d = rules.unit(u.kind);
                    d.domain == Domain::Air && d.is_combat()
                })
                .map(value)
                .sum::<i32>();
        } else {
            bonus += runtime
                .units_at(tile)
                .filter_map(|id| state.units().get(id))
                .filter(|u| rules.unit(u.kind).anti_air > 0)
                .map(value)
                .sum::<i32>();
        }
    }
    bonus
}
