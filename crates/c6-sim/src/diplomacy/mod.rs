//! Diplomacy: war/peace, open borders, grievances, city-state envoys, loyalty, and governors.

pub mod loyalty;

use c6_core::PlayerId;
use c6_state::{GameState, PlayerKind, WorldMut};

pub fn can_declare_war(state: &GameState, actor: PlayerId, target: PlayerId) -> Result<(), &'static str> {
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

pub fn can_make_peace(state: &GameState, actor: PlayerId, target: PlayerId) -> Result<(), &'static str> {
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
}

pub fn can_send_envoy(state: &GameState, actor: PlayerId, city_state: PlayerId) -> Result<(), &'static str> {
    let a = state.players().get(actor).ok_or("unknown actor")?;
    let cs = state.players().get(city_state).ok_or("unknown city-state")?;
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
    if let Some(p) = world.player_mut(actor) {
        p.envoys_available = p.envoys_available.saturating_sub(1);
    }
    world.add_envoys(actor, city_state, 1);
}

/// Settle per-turn influence points toward earning new Envoys (100 influence -> 1 envoy).
pub fn settle_influence(world: &mut WorldMut<'_>, actor: PlayerId) {
    let Some(p) = world.player_mut(actor) else {
        return;
    };
    if p.kind != PlayerKind::Major {
        return;
    }
    p.influence_points += 100; // 1.0 base influence/turn (scaled *100)
    if p.influence_points >= 10_000 {
        p.influence_points -= 10_000;
        p.envoys_available = p.envoys_available.saturating_add(1);
    }
}
