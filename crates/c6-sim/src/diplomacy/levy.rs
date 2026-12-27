//! Temporary command of a city-state army. Only current replacements of the
//! original cohort return when control ends.
use crate::movement::ownership::{Source, change};
use c6_core::{PlayerId, UnitId};
use c6_rules::{CompiledRules, FormationClass};
use c6_state::{GameState, PlayerKind, WorldMut, diplomacy::Levy};

fn troops<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    city_state: PlayerId,
) -> impl Iterator<Item = UnitId> + 'a {
    state
        .players()
        .get(city_state)
        .into_iter()
        .flat_map(|p| p.units_in_slot_order())
        .filter(move |&id| {
            state.units().get(id).is_some_and(|unit| {
                let def = rules.unit(unit.kind);
                state.captured_from(id).unwrap_or(unit.owner) == city_state
                    && (def.is_combat() || def.formation == FormationClass::Support)
            })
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
    let mut eligible = troops(rules, state, city_state).peekable();
    eligible.peek()?;
    // The stock levy charges 25% of the unit type gold price, even for
    // veterans already grouped into corps or armies. Stack each discount
    // against the remaining percentage in Q8, then truncate to whole Gold.
    let price: i64 = eligible
        .map(|id| {
            let kind = state.units().get(id).unwrap().kind;
            4 * i64::from(crate::economy::construction::current_unit_cost(
                rules, state, actor, kind,
            ))
        })
        .sum();
    let mut rate = 25_i64 * 256;
    for effect in crate::modifiers::matching_modifiers(
        rules,
        state,
        c6_rules::TargetKind::Player,
        c6_rules::Channel::LevyDiscount,
        &crate::modifiers::EvalContext::for_player(actor),
    ) {
        if let c6_rules::ModifierOp::AddPercent(n) | c6_rules::ModifierOp::Add(n) = effect.def.op {
            let factor = (100 - i64::from(n)) * 256 / 100;
            rate = rate * factor / 256;
        }
    }
    Some(price * rate / (100 * 256) * 100)
}

/// CanLevyMilitary compares against the precise balance, strictly even
/// when the price is zero. Keep an unaffordable quote visible separately.
pub fn prepare(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    city_state: PlayerId,
) -> Result<i64, &'static str> {
    let cost = cost(rules, state, actor, city_state).ok_or("levy unavailable")?;
    let player = state.players().get(actor).ok_or("unknown player")?;
    if player.gold_precise() <= cost * c6_state::income::CENT {
        return Err("insufficient gold");
    }
    Ok(cost)
}

/// The provider's active counter survives the loss of the last soldier.
/// Only its commander may reset it, even with no survivors to transfer.
pub fn contract(state: &GameState, commander: PlayerId, city_state: PlayerId) -> Option<&Levy> {
    let index = return_index(state, commander, city_state)?;
    Some(&state.diplomacy().levies()[index])
}

pub(crate) fn return_index(
    state: &GameState,
    commander: PlayerId,
    city_state: PlayerId,
) -> Option<usize> {
    state
        .diplomacy()
        .levies()
        .iter()
        .position(|l| l.commander == commander && l.city_state == city_state)
}

pub(crate) fn apply(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    commander: PlayerId,
    city_state: PlayerId,
    cost: i64,
) {
    let units: Vec<_> = troops(rules, world.state(), city_state).collect();
    *world.player_mut(commander).unwrap().gold_mut() -= cost;
    let units = units
        .into_iter()
        .filter_map(|id| change(rules, world, id, commander, Source::Levy))
        .collect();
    // The provider ticks its own counter at Influence::DoTurn. In the usual
    // seat order it receives the first tick later in this same round.
    let duration = world.state().game_speed().adjust(30) as u32;
    let expires = world
        .state()
        .turn()
        .saturating_add(duration - u32::from(commander.index() < city_state.index()));
    world.add_levy(Levy {
        commander,
        city_state,
        units,
        expires,
    });
    super::influence::levied(rules, world, commander, city_state);
}

pub(crate) fn recall(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    index: usize,
    destroyed: Option<PlayerId>,
) {
    let levy = world.remove_levy(index);
    let living = destroyed != Some(levy.city_state)
        && world
            .state()
            .players()
            .get(levy.city_state)
            .is_some_and(|p| p.alive);
    // A mid-levy upgrade changes the unit list order. Return survivors in
    // their current order so carrier/cargo interactions match acquisition.
    let units: Vec<_> = world
        .state()
        .players()
        .get(levy.commander)
        .into_iter()
        .flat_map(|p| p.units_in_slot_order())
        .filter(|id| levy.units.contains(id))
        .collect();
    for id in units {
        if world
            .state()
            .units()
            .get(id)
            .is_some_and(|u| u.owner == levy.commander)
        {
            if living {
                change(rules, world, id, levy.city_state, Source::Recall);
            } else {
                world.delay_unit_death(id);
            }
        }
    }
}

pub(crate) fn recall_for(rules: &CompiledRules, world: &mut WorldMut<'_>, defeated: PlayerId) {
    for i in (0..world.state().diplomacy().levies().len()).rev() {
        let l = &world.state().diplomacy().levies()[i];
        if l.commander == defeated || l.city_state == defeated {
            recall(rules, world, i, Some(defeated));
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
        if l.expires < state.turn()
            || state.is_at_war(l.commander, l.city_state)
            || state.suzerain(l.city_state) != Some(l.commander)
            || !state.players().get(l.city_state).is_some_and(|p| p.alive)
        {
            recall(rules, world, i, None);
        }
    }
}

pub(super) fn provider_turn(rules: &CompiledRules, w: &mut WorldMut<'_>, provider: PlayerId) {
    let s = w.state();
    if let Some(index) = s
        .diplomacy()
        .levies()
        .iter()
        .position(|l| l.city_state == provider && l.expires <= s.turn())
    {
        recall(rules, w, index, None);
    }
}
