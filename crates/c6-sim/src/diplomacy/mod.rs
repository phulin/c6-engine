//! Diplomacy: war/peace, open borders, grievances, city-state envoys, loyalty, and governors.

pub mod congress;
pub mod deals;
pub mod levy;
pub mod loyalty;

use c6_core::PlayerId;
use c6_state::{GameState, PlayerKind, WorldMut};

pub fn can_declare_war(
    state: &GameState,
    actor: PlayerId,
    target: PlayerId,
) -> Result<(), &'static str> {
    if actor == target {
        return Err("cannot declare war on self");
    }
    let a = state.players().get(actor).ok_or("unknown actor")?;
    let b = state.players().get(target).ok_or("unknown target")?;
    if !a.alive || !b.alive {
        return Err("player eliminated");
    }
    if !state.diplomacy().has_met(actor, target) {
        return Err("have not met target");
    }
    if state.is_at_war(actor, target) {
        return Err("already at war");
    }
    let rel = state.diplomacy().get(actor, target);
    if rel.friendship || rel.alliance {
        return Err("active friendship or alliance");
    }
    if state.turn() < rel.peace_until {
        return Err("peace treaty still active");
    }
    Ok(())
}

pub fn apply_declare_war(world: &mut WorldMut<'_>, actor: PlayerId, target: PlayerId) {
    world.set_war(actor, target, true);
    world.add_grievances(actor, target, 100);
    crate::economy::trade::cancel_routes_between(world, actor, target);
}

pub fn can_make_peace(
    state: &GameState,
    actor: PlayerId,
    target: PlayerId,
) -> Result<(), &'static str> {
    if actor == target {
        return Err("cannot make peace with self");
    }
    let b = state.players().get(target).ok_or("unknown target")?;
    if matches!(b.kind, PlayerKind::Barbarian | PlayerKind::FreeCities) {
        return Err("cannot make peace with barbarians or free cities");
    }
    let rel = state.diplomacy().get(actor, target);
    if !rel.at_war {
        return Err("not at war");
    }
    if state.turn() < rel.war_declared_turn + 10 {
        return Err("war must last at least 10 turns before peace");
    }
    Ok(())
}

pub fn apply_make_peace(world: &mut WorldMut<'_>, actor: PlayerId, target: PlayerId) {
    world.set_war(actor, target, false);
    crate::lifecycle::ownership::reset_occupation(world, actor, Some(target));
    crate::lifecycle::ownership::reset_occupation(world, target, Some(actor));
}

pub fn can_send_envoy(
    state: &GameState,
    actor: PlayerId,
    city_state: PlayerId,
) -> Result<(), &'static str> {
    let a = state.players().get(actor).ok_or("unknown actor")?;
    let cs = state
        .players()
        .get(city_state)
        .ok_or("unknown city-state")?;
    if cs.kind != PlayerKind::CityState || !cs.alive {
        return Err("target is not a living city-state");
    }
    if !state.diplomacy().has_met(actor, city_state) {
        return Err("have not met city-state");
    }
    if state.is_at_war(actor, city_state) {
        return Err("at war with city-state");
    }
    if a.envoys_available == 0 {
        return Err("no envoys available");
    }
    Ok(())
}

pub fn apply_send_envoy(world: &mut WorldMut<'_>, actor: PlayerId, city_state: PlayerId) {
    if let Some(mut p) = world.player_mut(actor) {
        p.envoys_available = p.envoys_available.saturating_sub(1);
    }
    world.add_envoys(actor, city_state, 1);
}

/// Stock rules convenience entry point.
pub fn settle_influence(world: &mut WorldMut<'_>, actor: PlayerId) {
    settle_influence_with_rules(c6_rules::stock_rules().0, world, actor);
}

pub fn settle_influence_with_rules(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    let state = world.state();
    let Some(p) = state
        .players()
        .get(actor)
        .filter(|p| p.kind == PlayerKind::Major)
    else {
        return;
    };
    let gov = rules.government(p.government);
    let bonus = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::Player,
        c6_rules::Channel::InfluencePerTurn,
        &crate::modifiers::EvalContext::for_player(actor),
    );
    let suzerainties = state
        .players()
        .iter()
        .filter(|(id, other)| {
            other.alive && other.kind == PlayerKind::CityState && state.suzerain(*id) == Some(actor)
        })
        .count();
    let favor = 1 + crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::Player,
        c6_rules::Channel::FavorPerSuzerainty,
        &crate::modifiers::EvalContext::for_player(actor),
    );
    let allies = state.diplomacy().allies(actor).count() as i32;
    let mut p = world.player_mut(actor).unwrap();
    p.diplomatic_favor = p
        .diplomatic_favor
        .saturating_add(gov.favor + favor * suzerainties as i32 + allies);
    p.influence_points += (gov.influence as i32 + bonus) * 100;
    let threshold = gov.influence_threshold as i32 * 100;
    while threshold > 0 && p.influence_points >= threshold {
        p.influence_points -= threshold;
        p.envoys_available = p.envoys_available.saturating_add(gov.envoys as u16);
    }
}
