//! Diplomacy: war/peace, open borders, grievances, city-state envoys, loyalty, and governors.

use c6_core::EntityId;
pub mod agreements;
pub mod alliances;
pub(crate) mod borders;
pub(crate) mod casus;
pub use casus::can_declare_war_with_cause;
pub mod assets;
pub mod congress;
pub mod conquest;
pub mod deals;
pub(crate) mod influence;
pub mod intelligence;
pub mod levy;
pub mod loyalty;
pub mod meetings;
pub mod missions;
pub(crate) mod opinion;
pub(crate) mod quests;
pub(crate) mod sessions;
pub mod statements;
pub mod weariness;

use c6_core::PlayerId;
use c6_state::{GameState, PlayerKind, WorldMut};

pub(crate) mod war;
pub use war::{apply_declare_war, apply_make_peace, can_declare_war, can_make_peace};

fn check_influence(
    state: &GameState,
    actor: PlayerId,
    city_state: PlayerId,
) -> Result<u16, &'static str> {
    let a = state.players().get(actor).ok_or("unknown actor")?;
    if !a.alive || a.kind != PlayerKind::Major {
        return Err("only living majors can send envoys");
    }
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
    // Only the aggressor is blocked. A minor joining its suzerain's war
    // can still lose that suzerain to an enemy envoy.
    if state.diplomacy().get(actor, city_state).influence_blocked {
        return Err("influence blocked by declaration of war");
    }
    Ok(a.envoys_available)
}

pub fn can_send_envoy(
    state: &GameState,
    actor: PlayerId,
    city_state: PlayerId,
) -> Result<(), &'static str> {
    if check_influence(state, actor, city_state)? == 0 {
        return Err("no envoys available");
    }
    Ok(())
}

pub fn apply_send_envoy(world: &mut WorldMut<'_>, actor: PlayerId, city_state: PlayerId) {
    send_envoy(c6_rules::stock_rules().0, world, actor, city_state);
    war::align_minors(c6_rules::stock_rules().0, world, &mut Vec::new());
}

pub(crate) fn send_envoy(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    city_state: PlayerId,
) {
    let Ok(available @ 1..) = check_influence(world.state(), actor, city_state) else {
        return;
    };
    grant_envoy(rules, world, actor, city_state);
    if let Some(mut p) = world.player_mut(actor) {
        p.set_envoys_available(available - 1);
    }
}

pub(crate) fn give_free_envoy(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    city_state: PlayerId,
) {
    if check_influence(world.state(), actor, city_state).is_ok() {
        grant_envoy(rules, world, actor, city_state);
    }
}

fn grant_envoy(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    city_state: PlayerId,
) {
    let s = world.state();
    let bonus = |s: &GameState, channel| {
        crate::modifiers::sum_i32(
            rules,
            s,
            c6_rules::TargetKind::Player,
            channel,
            &crate::modifiers::EvalContext::for_player(actor),
        )
    };
    // XP2 changes the real delegation separately for each applicable
    // bonus. An earlier grant can change the rival, convert the capital
    // or complete a quest before the next requirement is evaluated.
    if s.diplomacy().get(actor, city_state).envoys_sent == 0 {
        let first = bonus(s, c6_rules::Channel::FirstEnvoyBonus);
        if first > 0 {
            influence::grant(rules, world, actor, city_state, first as u16);
        }
    }
    let s = world.state();
    if let Some(rival) = s.suzerain(city_state)
        && rival != actor
        && s.players().get(rival).map(|p| p.government)
            != s.players().get(actor).map(|p| p.government)
    {
        let extra = bonus(s, c6_rules::Channel::RivalEnvoyBonus);
        if extra > 0 {
            influence::grant(rules, world, actor, city_state, extra as u16);
        }
    }
    let s = world.state();
    let religious_bonus = bonus(s, c6_rules::Channel::SameReligionEnvoyBonus);
    if religious_bonus > 0 {
        let majority = |id| crate::progression::culture::majority_religion(s, s.players().get(id)?);
        if majority(actor).is_some_and(|religion| majority(city_state) == Some(religion)) {
            influence::grant(rules, world, actor, city_state, religious_bonus as u16);
        }
    }
    influence::grant(rules, world, actor, city_state, 1);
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
    favor_income(rules, world, actor);
    influence_income(rules, world, actor)
}

pub(crate) fn influence_income(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    levy::provider_turn(rules, world, actor);
    let state = world.state();
    let Some(p) = state
        .players()
        .get(actor)
        .filter(|p| p.kind == PlayerKind::Major)
    else {
        return;
    };
    let gov = rules.governments.get(p.government.index());
    let bonus = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::Player,
        c6_rules::Channel::InfluencePerTurn,
        &crate::modifiers::EvalContext::for_player(actor),
    );
    let ctx = crate::modifiers::EvalContext::for_player(actor);
    let disabled =
        crate::modifiers::has_flag(rules, state, c6_rules::RuleFlag::DisableInfluence, &ctx);
    let ally_bonus = state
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
    if disabled || p.cities.is_empty() {
        return;
    }
    let points = gov.map_or(0, |g| g.influence as i32) + bonus + ally_bonus;
    // Monarchy also multiplies policy, building and alliance influence.
    // Keep the half point in the same hundredths account as the threshold.
    let percent = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::Player,
        c6_rules::Channel::InfluencePercent,
        &ctx,
    );
    *world.player_mut(actor).unwrap().influence_points_mut() += points * (100 + percent);
    check_envoys(rules, world, actor);
}

pub(crate) fn check_envoys(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    let state = world.state();
    let Some(gov) = rules
        .governments
        .get(state.players().get(actor).unwrap().government.index())
    else {
        return;
    };
    let threshold = state
        .game_speed()
        .adjust(i32::from(gov.influence_threshold))
        * 100;
    let mut p = world.player_mut(actor).unwrap();
    while threshold > 0 && p.influence_points >= threshold {
        *p.influence_points_mut() -= threshold;
        p.set_envoys_available(p.envoys_available.saturating_add(gov.envoys as u16));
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
            // DiplomaticRelations processes met, ever-alive major pairs only.
            if ab.at_war
                || !ab.met
                || ![a, b].into_iter().all(|id| {
                    s.players()
                        .get(id)
                        .is_some_and(|p| p.kind == PlayerKind::Major)
                })
            {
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
                    .any(|c| c.original_owner == founder && c.is_original_capital)
                    .then_some(3)
                    .unwrap_or_else(|| {
                        i32::from(s.diplomacy().get(owner, founder).occupies_original_city)
                    })
            };
            let decay =
                10 - s.world_era() as i32 - occupation(causer, holder) + occupation(holder, causer);
            world.add_grievances(causer, holder, -decay.min(net.abs()));
        }
    }
}

pub(crate) fn award_favor(rules: &c6_rules::CompiledRules, world: &mut WorldMut<'_>) {
    for i in 0..world.state().players().slot_count() {
        let actor = PlayerId::from_index(i);
        if world
            .state()
            .players()
            .get(actor)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        {
            favor_income(rules, world, actor);
        }
    }
}

fn favor_income(rules: &c6_rules::CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let state = world.state();
    let Some(p) = state
        .players()
        .get(actor)
        .filter(|p| p.kind == PlayerKind::Major)
    else {
        return;
    };
    let gov = rules.governments.get(p.government.index());
    let ctx = crate::modifiers::EvalContext::for_player(actor);
    let government_favor = gov.filter(|_| p.anarchy.is_none()).map_or(0, |g| {
        let per_slot = crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::Player,
            c6_rules::Channel::FavorPerWildcard,
            &ctx,
        );
        if per_slot <= 0 {
            return g.favor;
        }
        // Congress counts slot types, including empty positions.
        let slots = crate::progression::government::policy_slots(rules, state, p);
        g.favor + per_slot * i32::from(slots[c6_rules::PolicySlotKind::Wildcard as usize])
    });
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
    let extra = missions::favor(rules, state, actor)
        + crate::progression::culture::tourism_favor(rules, state, actor)
        + crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::Player,
            c6_rules::Channel::DiplomaticFavor,
            &ctx,
        )
        + p.cities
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
    // XP2 sums signed balances before applying the 200 grievance
    // allowance. Only living major civilizations hold a balance here.
    let grievances: i32 = state
        .players()
        .iter()
        .filter(|(id, other)| *id != actor && other.alive && other.kind == PlayerKind::Major)
        .map(|(id, _)| {
            let d = state.diplomacy();
            d.get(actor, id).grievances - d.get(id, actor).grievances
        })
        .sum();
    let grievance_favor = ((200 - grievances) / 50).clamp(-10, 0);
    // Captured capitals still count after their founder is defeated.
    let capitals = p
        .cities
        .iter()
        .filter_map(|&id| state.cities().get(id))
        .filter(|c| {
            c.is_original_capital
                && c.original_owner != actor
                && state
                    .players()
                    .get(c.original_owner)
                    .is_some_and(|owner| owner.kind == PlayerKind::Major)
        })
        .count() as i32;
    let pollution = state.climate().favor_change(actor);
    let allies = state
        .living_allies(actor)
        .map(|(id, _)| {
            i32::from(
                state
                    .diplomacy()
                    .get(actor, id)
                    .alliance_level(state.game_speed()),
            )
        })
        .sum::<i32>();
    let mut p = world.player_mut(actor).unwrap();
    p.set_diplomatic_favor(
        p.diplomatic_favor
            .saturating_add(
                government_favor
                    + favor * suzerainties as i32
                    + allies
                    + extra
                    + pollution
                    + grievance_favor
                    - 5 * capitals,
            )
            .max(0),
    );
}
