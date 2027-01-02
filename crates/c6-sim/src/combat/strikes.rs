//! Ranged strikes from cities and defensible districts share targeting and damage.
use super::{
    COMBAT_FORECAST_ROLL, COMBAT_MAX_EXTRA_DAMAGE, CombatError, CombatForecast, CombatOutcome,
    CombatTarget, city_strike_strength, damage, district, strength,
};
use crate::WorldMut;
use crate::state::{GameState, Unit};
use c6_core::{CityId, DistrictId, PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, CompiledRules, DistrictRole};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Site {
    City(CityId),
    District(DistrictId),
}

#[derive(Clone, Copy, Debug)]
pub struct StrikePlan {
    site: Site,
    city: CityId,
    plot: PlotId,
    pub target: UnitId,
}

/// Each armed site receives its own allowance. Changing governors during
/// the turn cannot retroactively grant or revoke a restored shot.
pub(crate) fn allowance(s: &GameState, city: CityId) -> u8 {
    let c = s.cities().get(city).unwrap();
    1 + u8::from(
        s.players()
            .get(c.owner)
            .unwrap()
            .has_established_promotion(city, c6_rules::GovernorPromotion::Embrasure),
    )
}

pub(crate) fn restore(w: &mut WorldMut<'_>, city: CityId) {
    restore_sites(w, city, false);
}

/// Player::Districts::Create restores the attack allowance before
/// Manager::Transfer copies damage. The new sites start at full health.
pub(crate) fn restore_created(w: &mut WorldMut<'_>, city: CityId) {
    restore_sites(w, city, true);
}

fn restore_sites(w: &mut WorldMut<'_>, city: CityId, created: bool) {
    let c = w.state().cities().get(city).unwrap();
    if c.outer_max_hp <= 0 {
        return;
    }
    let count = allowance(w.state(), city);
    let capacity = c.outer_max_hp;
    let center = c.plot;
    let districts = c.districts.clone();
    if (created || c.outer_hp > 0) && c.strikes_remaining != count {
        w.set_city_strikes(city, count);
    }
    for id in districts {
        if let Some(d) = w.state().districts().get(id)
            && d.plot != center
            && d.strikes_remaining != count
            && if created {
                d.max_hp > 0
            } else {
                district::outer_hp(d, capacity) > 0
            }
        {
            w.set_district_strikes_remaining(id, count);
        }
    }
}

pub fn origin(state: &GameState, actor: PlayerId, site: Site) -> Option<(CityId, PlotId)> {
    origin_for(state, actor, site, false)
}

pub(crate) fn origin_for(
    state: &GameState,
    actor: PlayerId,
    site: Site,
    next: bool,
) -> Option<(CityId, PlotId)> {
    let rules = state.rules();
    match site {
        Site::City(id) => {
            let c = state.cities().get(id)?;
            (c.owner == actor
                && c.outer_hp > 0
                && (next || c.strikes_remaining > 0)
                && !state
                    .board()
                    .district(c.plot)
                    .and_then(|id| state.districts().get(id))
                    .is_some_and(|d| d.pillaged || !d.completed))
            .then_some((id, c.plot))
        }
        Site::District(id) => {
            let d = state.districts().get(id)?;
            let c = state.cities().get(d.city)?;
            let def = rules.district(d.kind);
            (c.owner == actor
                && district::outer_hp(d, c.outer_max_hp) > 0
                && def.defensible
                && def.role != DistrictRole::Center
                && d.completed
                && !d.pillaged
                && d.max_hp > 0
                && (next || d.strikes_remaining > 0))
                .then_some((d.city, d.plot))
        }
    }
}

fn eligible_defender(r: &CompiledRules, u: &Unit) -> bool {
    let def = r.unit(u.kind);
    def.is_combat()
        && def.on_primary_layer()
        && !matches!(
            def.formation,
            c6_rules::FormationClass::Civilian | c6_rules::FormationClass::Support
        )
}

pub fn prepare(
    state: &GameState,
    actor: PlayerId,
    site: Site,
    target: UnitId,
) -> Result<StrikePlan, CombatError> {
    candidate(state, actor, site, target, false)
}
pub fn candidate(
    state: &crate::state::GameState,
    actor: PlayerId,
    site: Site,
    target: UnitId,
    score_support: bool,
) -> Result<StrikePlan, CombatError> {
    let rules = state.rules();

    let (city, plot) = origin(state, actor, site).ok_or(CombatError::CityCannotStrike)?;
    let defender = state
        .units()
        .get(target)
        .ok_or(CombatError::NoValidTarget)?;
    let p = state
        .players()
        .get(actor)
        .ok_or(CombatError::CityCannotStrike)?;
    if !crate::visibility::sees_unit(state, p, defender) {
        return Err(CombatError::NotVisible);
    }
    if !state.is_at_war(actor, defender.owner) {
        return Err(CombatError::NotAtWar);
    }
    // RangeAttack is a plot command. A caller supplying a unit ID may
    // neither shoot through defenses nor single out a weaker passenger.
    // The district overload of GetBestDefender has no air exclusion.
    // TestRangedAttackInto and RangedAttackInto both use that overload.
    let support = score_support
        && p.kind != crate::state::PlayerKind::Major
        && rules.unit(defender.kind).formation == c6_rules::FormationClass::Support
        && state
            .units_at(defender.plot)
            .filter(|&id| {
                state
                    .units()
                    .get(id)
                    .is_some_and(|u| rules.unit(u.kind).on_primary_layer())
            })
            .count()
            == 1;
    if !support
        && (super::field_target(state, actor, defender.plot) != Some(CombatTarget::Unit(target))
            || !eligible_defender(rules, defender))
    {
        return Err(CombatError::NoValidTarget);
    }
    if !(1..=2).contains(&state.board().geometry().distance(plot, defender.plot)) {
        return Err(CombatError::OutOfRange);
    }
    if !crate::visibility::clear_shot(state, p, plot, defender.plot, None) {
        return Err(CombatError::CannotAttack);
    }
    Ok(StrikePlan {
        site,
        city,
        plot,
        target,
    })
}

fn numbers(
    state: &crate::state::GameState,
    plan: StrikePlan,
    roll: i32,
    projected: Option<PlotId>,
) -> CombatForecast {
    let defender = state.units().get(plan.target).unwrap();
    let c = state.cities().get(plan.city).unwrap();
    let (target, hp) = match plan.site {
        Site::City(id) => (CombatTarget::City(id), c.outer_hp),
        Site::District(id) => (
            CombatTarget::District(id),
            district::outer_hp(state.districts().get(id).unwrap(), c.outer_max_hp),
        ),
    };
    let percent = i32::from(c.outer_max_hp - hp) * 100 / i32::from(c.outer_max_hp);
    let garrison = district::garrison(state, plan.plot, true);
    let penalty = garrison.map_or_else(
        || strength::damage_fraction_q8(percent) * 10,
        |u| strength::wound_q8(state, u, percent),
    );
    // XP2 includes the strike bonus in the district rating and again
    // in the attack modifier for ordinary ranged combat.
    let atk = 256
        * (city_strike_strength(state, plan.city)
            + strength::strike_bonus(state, plan.city)
            + strength::player_strength(state, c.owner, None)
            + state.congress().emergency_strike(c.owner, defender.owner))
        - penalty;
    let def = strength::unit_strength_q8(
        state,
        plan.target,
        false,
        AttackMode::Ranged,
        Some(target),
        plan.plot,
        projected.unwrap_or(defender.plot),
        projected.map_or(strength::StrengthRole::Primary, |_| {
            strength::StrengthRole::Projected(defender.owner)
        }),
        None,
    )
    .unwrap_or_default();
    CombatForecast {
        capture: None,
        pillaged: false,
        attacker_strength: (atk + 128) >> 8,
        defender_strength: (def + 128) >> 8,
        defender_damage: damage::damage_q8(atk, def, roll, Unit::MAX_HP as i32, 0),
        attacker_damage: 0,
        wall_damage: 0,
    }
}

pub fn forecast(state: &crate::state::GameState, plan: StrikePlan) -> CombatForecast {
    numbers(state, plan, COMBAT_FORECAST_ROLL, None)
}

pub(crate) fn apply(world: &mut WorldMut<'_>, plan: StrikePlan) -> CombatOutcome {
    let rules = world.rules();
    let roll = world.draw_gameplay(COMBAT_MAX_EXTRA_DAMAGE) as i32;
    let result = numbers(world.state(), plan, roll, None);
    match plan.site {
        Site::City(id) => world.consume_city_strike(id),
        Site::District(id) => world.consume_district_strike(id),
    }
    world.set_unit_hp(
        plan.target,
        world
            .unit(plan.target)
            .hp
            .saturating_sub(result.defender_damage as i16),
    );
    let target = world.state().units().get(plan.target).unwrap();
    if super::experience::eligible(rules, target) && rules.unit(target.kind).is_combat() {
        super::experience::award(
            world,
            plan.target,
            2,
            Some(world.state().cities().get(plan.city).unwrap().owner),
            target.plot,
        );
    }
    let killed = world
        .state()
        .units()
        .get(plan.target)
        .is_some_and(|u| u.hp <= 0);
    if let Some(battle) =
        crate::diplomacy::weariness::Battle::strike(world.state(), plan.city, plan.target)
    {
        battle.apply(world, false, killed);
    }
    if let Some(unit) = world.state().units().get(plan.target) {
        crate::progression::archaeology::battle(
            world,
            world.state().cities().get(plan.city).unwrap().owner,
            unit.owner,
            unit.plot,
            killed,
        );
    }
    if killed {
        let owner = world.state().cities().get(plan.city).unwrap().owner;
        crate::diplomacy::congress::emergency::hostile::combat(
            world,
            owner,
            world.state().units().get(plan.target).unwrap().owner,
        );
        super::history::loss(world, plan.target, owner);
        crate::progression::boosts::kill(world, owner, None, Some(plan.target), true);
        crate::progression::ages::quests::kill(world, owner, None, plan.target);
        crate::lifecycle::destroy_unit(world, plan.target);
    } else {
        crate::movement::orders::attacked(world, plan.target);
    }
    CombatOutcome {
        attacker_strength: result.attacker_strength,
        defender_strength: result.defender_strength,
        defender_damage: result.defender_damage,
        attacker_damage: 0,
        wall_damage: 0,
        defender_killed: killed,
        attacker_killed: false,
        city_captured: None,
    }
}

/// Current defenses for a visible site or a revealed NPC assault objective. District combat
/// eligibility depends on outer defenses, independently of spent shots.
#[derive(Clone, Copy, Debug)]
pub struct AssaultSite {
    pub target: CombatTarget,
    pub max_hp: i16,
    pub armed: bool,
    pub strike_strength: i32,
    pub allows_support: bool,
    pub siege_approach: bool,
}

pub fn assault_site(s: &GameState, actor: PlayerId, plot: PlotId) -> Option<AssaultSite> {
    if plot.index() >= s.board().plot_count()
        || !s.players().get(actor).is_some_and(|p| {
            p.visible.contains(plot.index())
                || p.kind != crate::state::PlayerKind::Major && p.discovered.contains(plot.index())
        })
    {
        return None;
    }
    let target = district::target(s, actor, plot)?;
    let (site, city, max_hp) = match target {
        CombatTarget::City(id) => (Site::City(id), id, s.cities().get(id)?.max_hp),
        CombatTarget::District(id) => {
            let d = s.districts().get(id)?;
            (Site::District(id), d.city, d.max_hp)
        }
        _ => return None,
    };
    let c = s.cities().get(city)?;
    let strike_strength =
        origin_for(s, c.owner, site, true).map_or(0, |_| city_strike_strength(s, city));
    let armed = strike_strength > 0;
    if matches!(target, CombatTarget::District(_)) && !armed {
        return None;
    }
    let support = super::formations::SiegeSupport::for_city(s, c);
    Some(AssaultSite {
        target,
        max_hp,
        armed,
        strike_strength,
        allows_support: support.ram || support.tower,
        siege_approach: if s.players().get(c.owner)?.kind == crate::state::PlayerKind::FreeCities {
            crate::economy::defenses::urban(s, c) == 0
        } else {
            support.ram && support.tower
        },
    })
}

/// Reverse exchange in tactical planning, without a reach or cooldown
/// check. This does not grant the site an actual ranged attack.
pub fn projected_return(
    state: &crate::state::GameState,
    unit: UnitId,
    plot: PlotId,
    defender_plot: PlotId,
) -> Option<CombatForecast> {
    let r = state.rules();

    let defender = state.units().get(unit)?;
    let info = assault_site(state, defender.owner, plot)?;
    if !info.armed || !eligible_defender(r, defender) {
        return None;
    }
    let (site, city) = match info.target {
        CombatTarget::City(id) => (Site::City(id), id),
        CombatTarget::District(id) => (Site::District(id), state.districts().get(id)?.city),
        _ => return None,
    };
    Some(numbers(
        state,
        StrikePlan {
            site,
            city,
            plot,
            target: unit,
        },
        COMBAT_FORECAST_ROLL,
        Some(defender_plot),
    ))
}
