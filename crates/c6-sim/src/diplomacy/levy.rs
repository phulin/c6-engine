//! Temporary command of a city-state army. Track stable unit IDs so casualties
//! stay dead, upgrades persist and newly trained defenders remain at home.
use c6_core::{PlayerId, UnitId};
use c6_rules::{CompiledRules, FormationClass, UnitClass};
use c6_state::{GameState, PlayerKind, StandingOrder, WorldMut, diplomacy::Levy};

fn troops<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    city_state: PlayerId,
) -> impl Iterator<Item = (UnitId, i64)> + 'a {
    state
        .players()
        .get(city_state)
        .into_iter()
        .flat_map(|p| p.units.iter())
        .filter_map(move |&id| {
            let unit = state.units().get(id)?;
            let def = rules.unit(unit.kind);
            (def.cost > 0
                && def.is_combat()
                && matches!(
                    def.formation,
                    FormationClass::LandCombat | FormationClass::Naval
                )
                && def.class != UnitClass::NavalCarrier)
                .then_some((
                    id,
                    i64::from(def.cost) * i64::from(unit.formation.cost_percent()),
                ))
        })
}

pub fn cost(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    city_state: PlayerId,
) -> Option<i64> {
    let minor = state.players().get(city_state)?;
    if !minor.alive
        || minor.kind != PlayerKind::CityState
        || !state.diplomacy().has_met(actor, city_state)
        || state.is_at_war(actor, city_state)
        || state.suzerain(city_state) != Some(actor)
        || state
            .diplomacy()
            .levies()
            .iter()
            .any(|l| l.city_state == city_state)
    {
        return None;
    }
    let cost = troops(rules, state, city_state)
        .map(|(_, cost)| cost)
        .sum::<i64>();
    let discount = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::Player,
        c6_rules::Channel::LevyDiscount,
        &crate::modifiers::EvalContext::for_player(actor),
    );
    (cost > 0).then_some(cost * i64::from(100 - discount.clamp(0, 100)) / 100)
}

fn hand_over(rules: &CompiledRules, world: &mut WorldMut<'_>, id: UnitId, recipient: PlayerId) {
    world.transfer_unit(id, recipient);
    if let Some(kind) = world.state().units().get(id).map(|u| u.kind) {
        crate::progression::boosts::unit_created(rules, world, recipient, kind);
    }
    world.edit_unit(id, |u| {
        u.standing_order = StandingOrder::None;
        u.movement = c6_core::MovementPoints::ZERO;
        u.fortified_turns = 0;
    });
    crate::movement::borders::changed_command(rules, world, id);
}

pub(crate) fn apply(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    commander: PlayerId,
    city_state: PlayerId,
    cost: i64,
) {
    let units: Vec<_> = troops(rules, world.state(), city_state)
        .map(|(id, _)| id)
        .collect();
    *world.player_mut(commander).unwrap().gold_mut() -= cost;
    for &id in &units {
        hand_over(rules, world, id, commander);
    }
    let mut units = units;
    units.retain(|id| world.state().units().get(*id).is_some());
    super::influence::levied(rules, world, commander, city_state);
    world.add_levy(Levy {
        commander,
        city_state,
        units,
        expires: world.state().turn().saturating_add(30),
    });
}

fn recall(rules: &CompiledRules, world: &mut WorldMut<'_>, index: usize) {
    let levy = world.remove_levy(index);
    let living = world
        .state()
        .players()
        .get(levy.city_state)
        .is_some_and(|p| p.alive);
    for id in levy.units {
        if world
            .state()
            .units()
            .get(id)
            .is_some_and(|u| u.owner == levy.commander)
        {
            if living {
                hand_over(rules, world, id, levy.city_state);
            } else {
                world.remove_unit(id);
            }
        }
    }
}

pub(crate) fn recall_for(rules: &CompiledRules, world: &mut WorldMut<'_>, defeated: PlayerId) {
    for i in (0..world.state().diplomacy().levies().len()).rev() {
        let l = &world.state().diplomacy().levies()[i];
        if l.commander == defeated || l.city_state == defeated {
            recall(rules, world, i);
        }
    }
}

pub fn settle(world: &mut WorldMut<'_>) {
    settle_with_rules(c6_rules::stock_rules().0, world)
}
pub(crate) fn settle_with_rules(rules: &CompiledRules, world: &mut WorldMut<'_>) {
    for i in (0..world.state().diplomacy().levies().len()).rev() {
        let state = world.state();
        let l = &state.diplomacy().levies()[i];
        if l.expires <= state.turn()
            || state.is_at_war(l.commander, l.city_state)
            || state.suzerain(l.city_state) != Some(l.commander)
            || !state.players().get(l.city_state).is_some_and(|p| p.alive)
        {
            recall(rules, world, i);
        }
    }
}
