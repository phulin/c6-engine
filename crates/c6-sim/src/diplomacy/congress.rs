//! Standard-speed regular World Congress. Previous resolutions expire
//! after the next session votes, before awards and refunds.
mod agenda;
mod ballots;
pub(crate) mod competitions;
mod effects;
pub mod emergency;
pub(crate) mod operations;
pub use operations::Order;
mod rewards;
mod targets;
use crate::GameEvent;
use crate::WorldMut;
use crate::state::congress::{Issue, Resolution, Vote};
use crate::state::{GameState, PlayerKind};
use c6_core::PlayerId;
use c6_rules::{CompiledRules, Era};
pub use targets::choices;

/// A resolution's target can still be changed after voting.
pub fn selections(
    r: &CompiledRules,
    s: &GameState,
    id: PlayerId,
    issue: Issue,
) -> Vec<crate::state::congress::Target> {
    if !major(s, id)
        || matches!(issue, Issue::Emergency(_) | Issue::Competition(_))
        || !s.congress().agenda.contains(&issue)
    {
        return vec![];
    }
    targets::available(r, s, id, issue)
}

pub const INTERVAL: u32 = 30;

/// Player::Congress::DoTurn combines resolution, civic and other changes
/// into one signed notification before espionage. Zero changes are silent.
pub(crate) fn report_points(w: &mut WorldMut<'_>, player: PlayerId, events: &mut Vec<GameEvent>) {
    let p = w.state().players().get(player).unwrap();
    let change = p
        .diplomatic_victory_points
        .wrapping_sub(p.reported_diplomatic_victory_points);
    if change != 0 {
        w.player_mut(player)
            .unwrap()
            .record_diplomatic_victory_points();
        events.push(GameEvent::DiplomaticVictoryPointsChanged { player, change });
    }
}

fn major(state: &GameState, id: PlayerId) -> bool {
    state
        .players()
        .get(id)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
}

/// Only modifiers attached to COLLECTION_MAJOR_PLAYERS use this gate.
/// City, unit and religion collections have their own scopes.
pub(crate) fn major_effects(
    s: &GameState,
    actor: PlayerId,
) -> Option<&crate::state::congress::Congress> {
    major(s, actor).then(|| s.congress())
}

pub fn validate(s: &GameState, actor: PlayerId, vote: Vote) -> Result<(), &'static str> {
    validate_with_rules(c6_rules::stock_rules().0, s, actor, vote)
}

pub(crate) fn validate_with_rules(
    r: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    vote: Vote,
) -> Result<(), &'static str> {
    let player = state.players().get(actor).ok_or("unknown voter")?;
    if !major(state, actor)
        || !state
            .congress()
            .pending(actor)
            .any(|i| i == vote.choice.target.issue())
    {
        return Err("no pending vote on this issue");
    }
    if !vote.choice.allows_voter(actor) {
        return Err("invalid vote by emergency target");
    }
    if vote.votes == 0 || vote.cost(state.game_speed()) > player.diplomatic_favor {
        return Err("invalid count or insufficient diplomatic favor");
    }
    if !choices(r, state, actor, vote.choice.target.issue()).contains(&vote.choice.target) {
        return Err("unavailable resolution target");
    }
    Ok(())
}

pub(crate) fn next_voter(s: &GameState) -> Option<PlayerId> {
    if s.congress().agenda.is_empty() {
        return None;
    }
    s.players().iter().find_map(|(id, _)| {
        (major(s, id) && s.congress().pending(id).next().is_some()).then_some(id)
    })
}

pub(crate) fn cast(world: &mut WorldMut<'_>, actor: PlayerId, vote: Vote) {
    let cost = vote.cost(world.state().game_speed());
    world
        .player_mut(actor)
        .unwrap()
        .change_diplomatic_favor(-cost);
    let turn = world.state().turn();
    world.edit_congress(|session| {
        session.set_ballot(actor, vote);
        if session.pending(actor).next().is_none() {
            let d = session.delegate_mut(actor);
            d.submitted = true;
            d.completed = Some(turn);
        }
    });
}

pub(crate) fn resolve(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) {
    let speed = world.state().game_speed();
    let mut ballots = Vec::new();
    world.edit_congress(|session| std::mem::swap(&mut ballots, &mut session.ballots));
    operations::defaults(rules, world.state(), &mut ballots);
    let mut agenda = Vec::new();
    world.edit_congress(|session| {
        session.selections.clear();
        for (_, d) in &mut session.delegates {
            d.submitted = false;
        }
        std::mem::swap(&mut agenda, &mut session.agenda);
    });
    ballots.retain(|(id, _)| major(world.state(), *id));
    if matches!(agenda.first(), Some(Issue::Emergency(_))) {
        for issue in agenda {
            if let Issue::Emergency(key) = issue {
                emergency::decide(world, key, &ballots, events);
            }
        }
        return;
    }
    let competition = agenda.iter().find_map(|i| match i {
        Issue::Competition(k) => Some(*k),
        _ => None,
    });
    let previous = effects::expire(rules, world);
    let winners: Vec<Resolution> = agenda
        .into_iter()
        .filter(|issue| !matches!(issue, Issue::Competition(_)))
        .filter_map(|issue| {
            let targets = targets::all(rules, world.state(), issue);
            ballots::tally(world.state(), &ballots, issue, &targets)
        })
        .collect();
    let turn = world.state().turn();
    for winner in winners {
        let issue = winner.target.issue();
        effects::apply(rules, world, winner);
        // Ordinary matching ballots award VP without the VictoryResolution flag.
        if winner.support
            && let crate::state::congress::Target::Player(id) = winner.target
        {
            crate::progression::ages::record_with_rules(
                rules,
                world,
                id,
                crate::progression::ages::Moment::DiplomaticVictoryResolution,
            );
        }
        for &(id, v) in ballots
            .iter()
            .filter(|(_, v)| v.choice.target.issue() == issue)
        {
            let refund =
                if issue == Issue::DiplomaticVictory && !winner.support && v.choice == winner {
                    let pct = crate::modifiers::sum_i32(
                        rules,
                        world.state(),
                        c6_rules::TargetKind::Player,
                        c6_rules::Channel::DiplomaticVoteRefundPercent,
                        &crate::modifiers::EvalContext::for_player(id),
                    );
                    v.cost(speed) * pct.clamp(0, 100) / 100
                } else {
                    0
                };
            let mut p = world.player_mut(id).unwrap();
            if v.choice == winner {
                p.change_diplomatic_favor(refund);
                p.change_diplomatic_victory_points(1);
            } else {
                let refund = if v.choice.support == winner.support {
                    v.cost(speed) / 2
                } else {
                    v.cost(speed)
                };
                p.change_diplomatic_favor(refund);
            }
        }
        world.edit_congress(|c| c.record_decision(turn, winner, &ballots));
        events.push(GameEvent::ResolutionPassed(winner));
    }
    crate::economy::congress::update_orders(rules, world, &previous);
    if let Some(kind) = competition {
        competitions::decide(world, kind, &ballots, events);
    }
}

pub fn advance(world: &mut WorldMut<'_>, events: &mut Vec<GameEvent>) {
    advance_with_rules(c6_rules::stock_rules().0, world, events)
}

pub(crate) fn advance_with_rules(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) {
    let turn = world.state().turn();
    let interval = world.state().game_speed().half(INTERVAL as i32) as u32;
    let era = world.state().world_era();
    if era < Era::Medieval {
        return;
    }
    if !world.state().congress().agenda.is_empty()
        // DoTurn selects just one segment. Once a special vote finishes,
        // an overdue ordinary session waits for the following world turn.
        || world.state().congress().last_special_session == Some(turn)
    {
        return;
    }
    if emergency::open(world, events) {
        store_favor(world);
        return;
    }
    if turn < world.state().congress().next_session.max(interval) {
        return;
    }
    let mut selection = agenda::select(rules, world);
    selection.extend(competitions::propose(rules, world));
    if selection.contains(&Issue::Luxury) && world.state().congress().luxury_targets.is_none() {
        let kinds = targets::map_luxuries(rules, world.state()).collect();
        world.edit_congress(|session| session.luxury_targets = Some(kinds));
    }
    world.edit_congress(|session| {
        // Regular stage one removes old, failed and completed discussions.
        // A still-running proposal continues to reserve the sender/target pair.
        session.begin_regular(turn);
        session.proposals.clear();
        session.decided_proposals.retain(|(_, key)| {
            session
                .emergencies
                .iter()
                .any(|e| e.key == *key && e.accepting_scores())
        });
        session.next_session = turn + interval;
        session.agenda = selection;
    });
    store_favor(world);
    events.push(GameEvent::CongressOpened);
}

fn store_favor(w: &mut WorldMut<'_>) {
    let balances: Vec<_> = w
        .state()
        .players()
        .iter()
        .filter(|(id, _)| major(w.state(), *id))
        .map(|(id, p)| (id, p.diplomatic_favor))
        .collect();
    w.edit_congress(|c| {
        for (id, favor) in balances {
            c.delegate_mut(id).entering_favor = favor;
        }
    });
}
