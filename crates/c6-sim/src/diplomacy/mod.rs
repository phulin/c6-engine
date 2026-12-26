//! Diplomacy: war/peace, open borders, grievances, city-state envoys, loyalty, and governors.

pub mod alliances;
pub mod congress;
pub mod deals;
pub mod intelligence;
pub mod levy;
pub mod loyalty;
pub mod weariness;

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
    crate::diplomacy::levy::settle(world);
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
    world.change_weariness(actor, target, -2000);
    world.change_weariness(target, actor, -2000);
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
    send_envoy(c6_rules::stock_rules().0, world, actor, city_state);
}

pub(crate) fn send_envoy(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    city_state: PlayerId,
) {
    let s = world.state();
    let bonus = |channel| {
        crate::modifiers::sum_i32(
            rules,
            s,
            c6_rules::TargetKind::Player,
            channel,
            &crate::modifiers::EvalContext::for_player(actor),
        )
    };
    let mut sent = 1;
    if s.diplomacy().get(actor, city_state).envoys_sent == 0 {
        sent += bonus(c6_rules::Channel::FirstEnvoyBonus);
    }
    if let Some(rival) = s.suzerain(city_state)
        && rival != actor
        && s.players().get(rival).map(|p| p.government)
            != s.players().get(actor).map(|p| p.government)
    {
        sent += bonus(c6_rules::Channel::RivalEnvoyBonus);
    }
    if let Some(mut p) = world.player_mut(actor) {
        p.envoys_available = p.envoys_available.saturating_sub(1);
    }
    world.add_envoys(actor, city_state, sent as u16);
    crate::diplomacy::levy::settle(world);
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
    let ctx = crate::modifiers::EvalContext::for_player(actor);
    let disabled =
        crate::modifiers::has_flag(rules, state, c6_rules::RuleFlag::DisableInfluence, &ctx);
    let extra = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::Player,
        c6_rules::Channel::DiplomaticFavor,
        &ctx,
    ) + p
        .cities
        .iter()
        .map(|&city| {
            crate::modifiers::sum_i32(
                rules,
                state,
                c6_rules::TargetKind::City,
                c6_rules::Channel::DiplomaticFavor,
                &crate::modifiers::EvalContext::for_city(actor, city),
            )
        })
        .sum::<i32>();
    let pollution = state.climate().favor_change(actor);
    let allies = state
        .diplomacy()
        .allies(actor)
        .map(|(id, _)| i32::from(state.diplomacy().get(actor, id).alliance_level()))
        .sum::<i32>();
    let ally_bonus = state
        .diplomacy()
        .ally_at_level(actor, c6_rules::Alliance::Economic, 2)
        .map_or(0, |ally| {
            state
                .players()
                .iter()
                .filter(|(id, other)| {
                    other.alive
                        && other.kind == PlayerKind::CityState
                        && state.suzerain(*id) == Some(ally)
                })
                .count() as i32
        });
    let mut p = world.player_mut(actor).unwrap();
    p.diplomatic_favor = p
        .diplomatic_favor
        .saturating_add(gov.favor + favor * suzerainties as i32 + allies + extra + pollution)
        .max(0);
    if disabled {
        return;
    }
    p.influence_points += (gov.influence as i32 + bonus + ally_bonus) * 100;
    let threshold = gov.influence_threshold as i32 * 100;
    while threshold > 0 && p.influence_points >= threshold {
        p.influence_points -= threshold;
        p.envoys_available = p.envoys_available.saturating_add(gov.envoys as u16);
    }
}

/// XP2 uses one balance per pair. The player causing the grievances
/// controls the Cyber Warfare exception. War freezes the whole balance.
pub fn decay_grievances(rules: &c6_rules::CompiledRules, world: &mut WorldMut<'_>) {
    let n = world.state().players().slot_count() as u32;
    for i in 0..n {
        for j in i + 1..n {
            let s = world.state();
            let (a, b) = (PlayerId::new(i), PlayerId::new(j));
            let ab = s.diplomacy().get(a, b);
            if ab.at_war {
                continue;
            }
            let net = ab.grievances - s.diplomacy().get(b, a).grievances;
            if net == 0 {
                continue;
            }
            let (causer, holder) = if net > 0 { (a, b) } else { (b, a) };
            if crate::modifiers::has_flag(
                rules,
                s,
                c6_rules::RuleFlag::DisableGrievanceDecay,
                &crate::modifiers::EvalContext::for_player(causer),
            ) {
                continue;
            }
            let occupation = |owner, founder| {
                s.players()
                    .get(owner)
                    .into_iter()
                    .flat_map(|p| p.cities.iter())
                    .filter_map(|&id| s.cities().get(id))
                    .filter(|c| c.original_owner == founder)
                    .map(|c| if c.is_original_capital { 3 } else { 1 })
                    .max()
                    .unwrap_or_default()
            };
            let decay =
                10 - s.world_era() as i32 - occupation(causer, holder) + occupation(holder, causer);
            world.add_grievances(causer, holder, -decay.min(net.abs()));
        }
    }
}
