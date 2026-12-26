//! Apply the event-driven part of beliefs through the normal modifier sources.
use super::*;
use c6_core::{BuildingKind, EntityId, PlotId};
use c6_rules::DistrictRole;
use c6_state::ProductionItem;

fn player_bonus(rules: &CompiledRules, state: &GameState, actor: PlayerId, ch: Channel) -> i32 {
    modifiers::sum_i32(
        rules,
        state,
        TargetKind::Player,
        ch,
        &EvalContext::for_player(actor),
    )
}

pub(crate) fn on_camp(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    unit: UnitId,
) {
    let faith = player_bonus(rules, world.state(), actor, Channel::CampFaith);
    let heal = player_bonus(rules, world.state(), actor, Channel::CampHeal);
    let p = world.player_mut(actor).unwrap();
    p.faith += i64::from(faith) * 100;
    if heal > 0 {
        world.edit_unit(unit, |u| u.hp = (i32::from(u.hp) + heal).min(100) as i16);
    }
}

pub(crate) fn on_kill(rules: &CompiledRules, w: &mut WorldMut<'_>, winner: UnitId, loser: UnitId) {
    let victor = w.state().units().get(winner).unwrap();
    let owner = victor.owner;
    let defeated = w.state().units().get(loser).unwrap();
    let def = rules.unit(defeated.kind);
    if !def.is_combat() {
        return;
    }
    let pct = modifiers::sum_i32(
        rules,
        w.state(),
        TargetKind::Unit,
        Channel::KillFaith,
        &EvalContext::for_unit(owner, winner, defeated.plot),
    );
    if pct > 0 {
        w.player_mut(owner).unwrap().faith += i64::from(pct) * i64::from(def.melee);
    }
}

pub(crate) fn on_founded(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    city: CityId,
) {
    if let Some(rel) = w.state().players().get(owner).and_then(|p| p.religion)
        && player_bonus(rules, w.state(), owner, Channel::ConvertNewCities) > 0
    {
        w.edit_city(city, |c| c.add_religion_pressure(rel, 200));
    }
}

pub(crate) fn holy_site(rules: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, plot: PlotId) {
    let c = w.state().cities().get(city).unwrap();
    let owner = c.owner;
    let center = c.plot;
    if modifiers::sum_i32(
        rules,
        w.state(),
        TargetKind::City,
        Channel::HolySiteBomb,
        &EvalContext::for_city(owner, city),
    ) == 0
    {
        return;
    }
    for p in w
        .state()
        .board()
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        let board = w.state().board();
        if board.geometry().distance(center, p) > 3
            || board.owner(p) == Some(owner)
            || board.district(p).is_some()
            || board.wonder(p).is_some()
            || w.state().in_park(p)
        {
            continue;
        }
        if let Some(old) = board.city_owner(p) {
            w.edit_city(old, |c| {
                c.territory.retain(|&q| q != p);
                c.worked_plots.retain(|&q| q != p);
            });
            crate::economy::reassign_citizens(rules, w, old);
        }
        w.claim_plot_for_city(city, p);
    }
    crate::economy::reassign_citizens(rules, w, city);
}

pub(crate) fn on_envoy(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    minor: PlayerId,
) {
    let pressure = player_bonus(rules, w.state(), actor, Channel::EnvoyPressure);
    if pressure <= 0 {
        return;
    }
    let Some(rel) = w.state().players().get(actor).and_then(|p| p.religion) else {
        return;
    };
    let city = w.state().players().get(minor).unwrap().capital;
    if w.state().cities().get(city).is_some() {
        w.edit_city(city, |c| c.add_religion_pressure(rel, pressure));
    }
}

pub(crate) fn check_conversion(rules: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    let c = w.state().cities().get(city).unwrap();
    let minor = c.owner;
    if !w
        .state()
        .players()
        .get(minor)
        .is_some_and(|p| p.kind == PlayerKind::CityState)
    {
        return;
    }
    let Some(actor) = c
        .majority_religion()
        .and_then(|id| w.state().religions().get(id))
        .map(|r| r.founder)
    else {
        return;
    };
    if w.state().diplomacy().get(actor, minor).conversion_rewarded {
        return;
    }
    let n = player_bonus(rules, w.state(), actor, Channel::ConversionEnvoys);
    if n > 0 {
        w.reward_conversion(actor, minor, n as u16);
    }
}

pub fn building_cost(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    city: CityId,
    building: BuildingKind,
) -> Result<i64, &'static str> {
    let c = state.cities().get(city).ok_or("unknown city")?;
    if c.owner != actor {
        return Err("city not owned");
    }
    crate::economy::can_produce(rules, state, city, ProductionItem::Building(building))?;
    let b = rules.building(building);
    if !matches!(
        rules.district(b.district).role,
        DistrictRole::Campus | DistrictRole::TheaterSquare
    ) || modifiers::sum_i32(
        rules,
        state,
        TargetKind::City,
        Channel::JesuitEducation,
        &EvalContext::for_city(actor, city),
    ) == 0
    {
        return Err("faith purchase unavailable");
    }
    Ok(i64::from(b.cost) * 200)
}
