//! Culture & Tourism progression and Culture Victory evaluation.

use c6_core::PlayerId;
use c6_rules::CompiledRules;
use c6_state::{GameState, PlayerKind, Victory, VictoryKind, WorldMut};

/// Per-turn Tourism output of `actor` (whole tourism points).
pub fn player_tourism_per_turn(rules: &CompiledRules, state: &GameState, actor: PlayerId) -> i32 {
    let Some(p) = state.players().get(actor) else {
        return 0;
    };
    let mut tourism = 0i32;

    for park in state.parks() {
        if state
            .cities()
            .get(park.city)
            .is_some_and(|c| c.owner == actor)
        {
            tourism += park
                .plots
                .iter()
                .map(|&plot| super::parks::appeal(rules, state, plot).max(0))
                .sum::<i32>();
        }
    }

    // Completed World Wonders: +2 base + 1 per era after wonder's era.
    for w in &rules.wonders {
        if let Some(cid) = state.wonder_city(w.kind)
            && state.cities().get(cid).is_some_and(|c| c.owner == actor)
        {
            let era_diff = (p.era as i32 - w.era as i32).max(0);
            tourism += 2 + era_diff;
        }
    }

    // Walls & Theater Squares / Amphitheaters & Holy Cities.
    for &cid in &p.cities {
        let Some(c) = state.cities().get(cid) else {
            continue;
        };
        tourism += super::works::owner_output(rules, state, c).1;
        if c.outer_max_hp > 0 {
            tourism += 1;
        }
        for bi in c.buildings.iter_ones() {
            if !c.pillaged_buildings.contains(bi) {
                tourism += rules.buildings[bi].tourism;
            }
        }
        if let Some(rid) = p.religion
            && state
                .religions()
                .get(rid)
                .is_some_and(|r| r.holy_city == cid)
        {
            tourism += 8;
        }
    }
    let percent = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::Player,
        c6_rules::Channel::TourismPercent,
        &crate::modifiers::EvalContext::for_player(actor),
    );
    tourism * (100 + percent).max(0) / 100
}

/// Settle per-turn Tourism against every met living major rival.
pub fn settle_tourism(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let base = player_tourism_per_turn(rules, world.state(), actor) as i64;
    if base <= 0 {
        return;
    }
    let bonus = |id, ch| {
        crate::modifiers::sum_i32(
            rules,
            world.state(),
            c6_rules::TargetKind::Player,
            ch,
            &crate::modifiers::EvalContext::for_player(id),
        )
    };
    let religious = if crate::modifiers::has_flag(
        rules,
        world.state(),
        c6_rules::RuleFlag::ProtectReligiousTourism,
        &crate::modifiers::EvalContext::for_player(actor),
    ) {
        0
    } else {
        super::works::relic_tourism(rules, world.state(), actor) as i64
    };
    let targets: Vec<(usize, i64)> = world
        .state()
        .players()
        .iter()
        .filter(|&(id, p)| {
            id != actor
                && p.alive
                && p.kind == PlayerKind::Major
                && world.state().diplomacy().has_met(actor, id)
        })
        .map(|(id, _)| {
            // +25% for Open Borders, +25% for active Trade Route to rival.
            let mut pct = 100i64;
            if world.state().diplomacy().has_open_borders(id, actor) {
                pct += 25;
            }
            let has_route = world.state().trade_routes().iter().any(|(_, r)| {
                r.owner == actor
                    && world
                        .state()
                        .cities()
                        .get(r.destination)
                        .is_some_and(|c| c.owner == id)
            });
            if has_route {
                pct += 25;
            }
            let penalty = if religious > 0 {
                i64::from(bonus(id, c6_rules::Channel::ReligiousTourismPenalty))
            } else {
                0
            };
            (
                id.index(),
                ((base - religious * penalty / 100).max(0) * pct) / 100,
            )
        })
        .collect();

    if let Some(mut p) = world.player_mut(actor) {
        for (idx, gain) in targets {
            if idx < p.cumulative_tourism.len() {
                p.cumulative_tourism[idx] = p.cumulative_tourism[idx].saturating_add(gain);
            }
        }
    }
}

/// Domestic Tourists = `floor(lifetime_culture_whole / 100)`.
#[inline]
pub fn domestic_tourists(state: &GameState, player: PlayerId) -> i64 {
    state
        .players()
        .get(player)
        .map_or(0, |p| (p.lifetime_culture / 100) / 100)
}

/// Visiting Foreign Tourists = sum over rivals of `floor(cumulative_tourism[r] / (200 * starting_majors))`.
pub fn visiting_tourists(state: &GameState, player: PlayerId) -> i64 {
    let Some(p) = state.players().get(player) else {
        return 0;
    };
    let denom = (200i64 * (state.starting_majors().max(2) as i64)).max(200);
    p.cumulative_tourism
        .iter()
        .enumerate()
        .filter(|&(idx, _)| idx != player.index())
        .map(|(_, &t)| t / denom)
        .sum()
}

/// Culture Victory: a living major player's Visiting Tourists strictly exceed every
/// other living major player's Domestic Tourists (requires at least 1 visiting tourist).
pub fn evaluate_culture_victory(state: &GameState) -> Option<Victory> {
    let majors = || {
        state
            .players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
    };
    for (pid, _) in majors() {
        let visiting = visiting_tourists(state, pid);
        if visiting <= 0 {
            continue;
        }
        let max_rival_domestic = majors()
            .filter(|(other, _)| *other != pid)
            .map(|(other, _)| domestic_tourists(state, other))
            .max()?;
        if visiting > max_rival_domestic {
            return Some(Victory {
                winner: pid,
                kind: VictoryKind::Culture,
                turn: state.turn(),
            });
        }
    }
    None
}
