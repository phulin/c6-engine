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
use crate::WorldMut;
use crate::state::congress::{Issue, Resolution, Vote};
use crate::state::{GameState, PlayerKind};
use c6_core::PlayerId;
use c6_rules::Era;
pub use targets::choices;

/// A resolution's target can still be changed after voting.
pub fn selections(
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
    targets::available(s, id, issue)
}

pub const INTERVAL: u32 = 30;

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

pub fn validate(state: &GameState, actor: PlayerId, vote: Vote) -> Result<(), &'static str> {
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
    if vote.votes == 0
        || u32::from(vote.votes) > Vote::limit(player.diplomatic_favor, state.game_speed())
    {
        return Err("invalid count or insufficient diplomatic favor");
    }
    if !choices(state, actor, vote.choice.target.issue()).contains(&vote.choice.target) {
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
    world.change_diplomatic_favor(actor, -cost);
    let turn = world.state().turn();
    world.cast_congress_ballot(actor, vote, turn);
}

pub(crate) fn resolve(world: &mut WorldMut<'_>) {
    let speed = world.state().game_speed();
    let mut ballots = world.take_congress_ballots();
    operations::defaults(world.state(), &mut ballots);
    let agenda = world.take_congress_agenda();
    ballots.retain(|(id, _)| major(world.state(), *id));
    if matches!(agenda.first(), Some(Issue::Emergency(_))) {
        for issue in agenda {
            if let Issue::Emergency(key) = issue {
                emergency::decide(world, key, &ballots);
            }
        }
        return;
    }
    let competition = agenda.iter().find_map(|i| match i {
        Issue::Competition(k) => Some(*k),
        _ => None,
    });
    let previous = effects::expire(world);
    let winners: Vec<Resolution> = agenda
        .into_iter()
        .filter(|issue| !matches!(issue, Issue::Competition(_)))
        .filter_map(|issue| {
            let targets = targets::all(world.state(), issue);
            ballots::tally(world.state(), &ballots, issue, &targets)
        })
        .collect();
    let turn = world.state().turn();
    for winner in winners {
        let issue = winner.target.issue();
        effects::apply(world, winner);
        // Ordinary matching ballots award VP without the VictoryResolution flag.
        if winner.support
            && let crate::state::congress::Target::Player(id) = winner.target
        {
            crate::progression::ages::record(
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
                    let pct = crate::modifiers::Evaluation::for_player(world.state(), id).sum_i32(
                        c6_rules::TargetKind::Player,
                        c6_rules::Channel::DiplomaticVoteRefundPercent,
                    );
                    v.cost(speed) * pct.clamp(0, 100) / 100
                } else {
                    0
                };
            if v.choice == winner {
                world.change_diplomatic_favor(id, refund);
                world.change_diplomatic_victory_points(id, 1);
            } else {
                let refund = if v.choice.support == winner.support {
                    v.cost(speed) / 2
                } else {
                    v.cost(speed)
                };
                world.change_diplomatic_favor(id, refund);
            }
        }
        world.record_congress_resolution(turn, winner, &ballots);
    }
    crate::economy::congress::update_orders(world, &previous);
    if let Some(kind) = competition {
        competitions::decide(world, kind, &ballots);
    }
}

pub fn advance(world: &mut WorldMut<'_>) {
    schedule(world);
    open_scheduled(world);
}

pub(crate) fn schedule(world: &mut WorldMut<'_>) {
    use crate::state::congress::Segment;
    let s = world.state();
    let c = s.congress();
    let interval = s.game_speed().half(INTERVAL as i32) as u32;
    let session = if s.world_era() < Era::Medieval
        || !c.agenda.is_empty()
        || c.last_special_session == Some(s.turn())
    {
        None
    } else if !c.proposals.is_empty() {
        Some(Segment::Special)
    } else if s.turn() >= c.next_session.max(interval) {
        Some(Segment::Regular)
    } else {
        None
    };
    world.schedule_congress(session);
}

pub(crate) fn open_scheduled(world: &mut WorldMut<'_>) {
    let Some(session) = world.state().congress().scheduled else {
        return;
    };
    world.schedule_congress(None);
    let turn = world.state().turn();
    let interval = world.state().game_speed().half(INTERVAL as i32) as u32;
    if session == crate::state::congress::Segment::Special {
        if emergency::open(world) {
            store_favor(world);
            return;
        }
        // A proposal can lapse during ordinary play. Only an actual
        // special ballot preempts a regular session due on this turn.
        if turn < world.state().congress().next_session.max(interval) {
            return;
        }
    }
    let mut selection = agenda::select(world);
    selection.extend(competitions::propose(world));
    if selection.contains(&Issue::Luxury) && world.state().congress().luxury_targets.is_none() {
        let kinds = targets::map_luxuries(world.state()).collect();
        world.set_congress_luxury_targets(kinds);
    }
    world.begin_regular_congress(turn, interval, selection);
    store_favor(world);
}

fn store_favor(w: &mut WorldMut<'_>) {
    let balances: Vec<_> = w
        .state()
        .players()
        .iter()
        .filter(|(id, _)| major(w.state(), *id))
        .map(|(id, p)| (id, p.diplomatic_favor))
        .collect();
    w.set_entering_diplomatic_favor(&balances);
}
