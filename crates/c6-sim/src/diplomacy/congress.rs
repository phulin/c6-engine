//! Standard-speed World Congress. Ballots stay private for one full roster
//! cycle and the previous resolutions expire when the next session opens.
use crate::GameEvent;
use c6_core::PlayerId;
use c6_rules::{Era, UnitClass};
use c6_state::congress::{Issue, Resolution, Target, Vote};
use c6_state::{GameState, PlayerKind, WorldMut};

pub const INTERVAL: u32 = 30;

fn major(state: &GameState, id: PlayerId) -> bool {
    state
        .players()
        .get(id)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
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
    if vote.votes == 0 || vote.cost() > player.diplomatic_favor {
        return Err("invalid count or insufficient diplomatic favor");
    }
    match vote.choice.target {
        Target::Religion(id) if state.religions().get(id).is_none() => Err("unknown religion"),
        Target::Player(id) if !major(state, id) => Err("target must be a living major player"),
        Target::Units(
            UnitClass::Civilian
            | UnitClass::Religious
            | UnitClass::Spy
            | UnitClass::Support
            | UnitClass::RockBand
            | UnitClass::Apostle,
        ) => Err("not a military class"),
        _ => Ok(()),
    }
}

pub(crate) fn cast(world: &mut WorldMut<'_>, actor: PlayerId, vote: Vote) {
    world.player_mut(actor).unwrap().diplomatic_favor -= vote.cost();
    world.edit_congress(|session| session.ballots.push((actor, vote)));
}

fn tally(ballots: &[(PlayerId, Vote)], issue: Issue) -> Option<Resolution> {
    let votes = || {
        ballots
            .iter()
            .map(|(_, v)| v)
            .filter(|v| v.choice.target.issue() == issue)
    };
    // Decide the outcome before tallying targets. Equal totals favor A,
    // then the first target proposed in the deterministic activation order.
    let mut sides = [0u32; 2];
    for v in votes() {
        sides[v.choice.support as usize] += u32::from(v.votes);
    }
    let support = sides[1] >= sides[0];
    let mut best = None;
    let mut most = 0;
    for v in votes().filter(|v| v.choice.support == support) {
        let count: u32 = votes()
            .filter(|other| other.choice == v.choice)
            .map(|other| u32::from(other.votes))
            .sum();
        if count > most {
            most = count;
            best = Some(v.choice);
        }
    }
    best
}

fn resolve(rules: &c6_rules::CompiledRules, world: &mut WorldMut<'_>, events: &mut Vec<GameEvent>) {
    let mut ballots = Vec::new();
    let mut agenda = Vec::new();
    world.edit_congress(|session| {
        std::mem::swap(&mut ballots, &mut session.ballots);
        std::mem::swap(&mut agenda, &mut session.agenda);
    });
    ballots.retain(|(id, _)| major(world.state(), *id));
    for issue in agenda {
        let Some(winner) = tally(&ballots, issue) else {
            continue;
        };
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
                    v.cost() * pct / 100
                } else {
                    0
                };
            let mut p = world.player_mut(id).unwrap();
            if v.choice == winner {
                p.diplomatic_favor = p.diplomatic_favor.saturating_add(refund);
                p.diplomatic_victory_points = p.diplomatic_victory_points.saturating_add(1);
            } else {
                let refund = if v.choice.support == winner.support {
                    v.cost() / 2
                } else {
                    v.cost()
                };
                p.diplomatic_favor = p.diplomatic_favor.saturating_add(refund);
            }
        }
        if let Target::Player(target) = winner.target {
            let mut p = world.player_mut(target).unwrap();
            let points = p.diplomatic_victory_points;
            p.diplomatic_victory_points = if winner.support {
                points.saturating_add(2)
            } else {
                points.saturating_sub(2)
            };
        } else {
            world.edit_congress(|session| session.resolutions.push(winner));
        }
        events.push(GameEvent::ResolutionPassed(winner));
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
    let era = world.state().world_era();
    if era < Era::Medieval {
        return;
    }
    if !world.state().congress().agenda.is_empty() {
        resolve(rules, world, events);
    }
    if turn >= world.state().congress().next_session {
        let religion = era <= Era::Industrial && world.state().religions().iter().next().is_some();
        world.edit_congress(|session| {
            session.resolutions.clear();
            session.next_session = turn + INTERVAL;
            session
                .agenda
                .extend([Issue::MilitaryAdvisory, Issue::Patronage]);
            if religion {
                session.agenda.push(Issue::WorldReligion);
            }
            if era >= Era::Modern {
                session.agenda.push(Issue::DiplomaticVictory);
            }
        });
        events.push(GameEvent::CongressOpened);
    }
}
