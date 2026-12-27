//! An exposed mission pauses for a route order. Police draw once from
//! completed districts, favoring shorter journeys. Then the agent rolls.
use super::{Effect, Outcome, effects, heist, offer_promotion, resolution::roll, sabotage};
use crate::{GameEvent, progression};
use c6_core::{DistrictKind, PlayerId};
use c6_rules::{CompiledRules, StockIds};
use c6_state::{
    GameState, PlayerKind, WorldMut,
    espionage::{Assignment, Escape, Mission, Station},
};

pub(super) fn pending(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    s: Station,
    job: Assignment,
    success: bool,
) -> Escape {
    if !success {
        return Escape::FailedMission;
    }
    match job.mission {
        Mission::SiphonFunds => Escape::Gold,
        Mission::StealTechBoost => sabotage::best_boost(rules, state, actor, s.owner)
            .map_or(Escape::FailedMission, Escape::Tech),
        Mission::GreatWorkHeist => heist::target(rules, state, actor, s)
            .map_or(Escape::FailedMission, |(work, _)| Escape::Work(work)),
        _ => Escape::Applied,
    }
}

pub fn routes<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    actor: PlayerId,
    index: u16,
) -> impl Iterator<Item = DistrictKind> + 'a {
    let city = state
        .players()
        .get(actor)
        .and_then(|p| p.espionage.spies.get(usize::from(index))?.as_ref())
        .filter(|a| a.escape.is_some())
        .and_then(|a| {
            let at = a.station?;
            super::post_plot(rules, state, at)?;
            state.cities().get(at.city)
        });
    rules.spy_routes.iter().copied().filter(move |&route| {
        city.is_some_and(|c| {
            c.districts
                .iter()
                .filter_map(|&id| state.districts().get(id))
                .any(|d| {
                    d.completed
                        && (d.kind == route || rules.district(d.kind).replaces == Some(route))
                })
        })
    })
}

fn police(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    index: u16,
    route: DistrictKind,
) -> bool {
    let turns = |k| u32::from(rules.district(k).spy_travel_turns.unwrap_or_default());
    let max = rules
        .spy_routes
        .iter()
        .copied()
        .map(turns)
        .max()
        .unwrap_or_default()
        + 1;
    let weight = |k| max - turns(k);
    let total = routes(rules, world.state(), actor, index).map(weight).sum();
    if total == 0 {
        return false;
    }
    let mut draw = world.gameplay_rng().below(total);
    for k in routes(rules, world.state(), actor, index) {
        let n = weight(k);
        if draw < n {
            return route == k;
        }
        draw -= n;
    }
    false
}

pub(super) fn resolve(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    index: u16,
    route: DistrictKind,
    events: &mut Vec<GameEvent>,
) {
    let Some(p) = world.state().players().get(actor) else {
        return;
    };
    let Some(mut agent) = p.espionage.spies[index as usize] else {
        return;
    };
    let Some(station) = agent.station.take() else {
        return;
    };
    let Some(loot) = agent.escape.take() else {
        return;
    };
    let (mission, success) = match loot {
        Escape::InterruptedPartisans { success } => (Mission::RecruitPartisans, success),
        _ => {
            let Some(job) = station.assignment else {
                return;
            };
            (job.mission, loot != Escape::FailedMission)
        }
    };
    let capital = p.capital;
    let covered = police(rules, world, actor, index, route);
    let bonus = effects(rules, agent)
        .map(|e| match e {
            Effect::Escape(n) => i32::from(n),
            _ => 0,
        })
        .sum::<i32>();
    // XP2 ResolveEscape passes no counterspy. The mission has already
    // accounted for the district guard.
    let needed = 10 - i32::from(agent.rank) - bonus + 4 * i32::from(covered);
    let draw = roll(world);
    let minor_center = mission == Mission::FabricateScandal
        && world
            .state()
            .players()
            .get(station.owner)
            .is_some_and(|p| p.kind == PlayerKind::CityState);
    let (survivor, outcome) = if draw >= needed {
        let promote = match loot {
            Escape::FailedMission | Escape::Applied | Escape::InterruptedPartisans { .. } => false,
            Escape::Gold => {
                if let Some(job) = station.assignment.filter(|job| job.siphon > 0) {
                    super::reward(rules, world, actor, station, job, agent.rank);
                    true
                } else {
                    false
                }
            }
            Escape::Tech(t) => {
                progression::boost_tech(rules, world, actor, t);
                true
            }
            Escape::Work(work) => heist::deliver(rules, world, actor, work),
        };
        if promote && matches!(loot, Escape::Tech(_) | Escape::Work(_)) {
            progression::ages::quests::award(
                rules,
                world,
                actor,
                c6_rules::Dedication::BodyguardOfLies,
                1,
            );
        }
        if promote {
            super::spy_report(world, station.owner, mission, Some(actor));
            offer_promotion(rules, world, actor, ids, &mut agent);
        }
        let time = rules.district(route).spy_travel_turns.unwrap_or_default();
        agent.station = Some(Station {
            city: capital,
            owner: actor,
            assignment: Some(Assignment {
                mission: Mission::Travel,
                completes: world.state().turn() + u32::from(time),
                siphon: 0,
            }),
        });
        (
            capital.is_some().then_some(agent),
            if success {
                Outcome::SuccessEscaped
            } else {
                Outcome::Escaped
            },
        )
    } else if draw >= needed - 2 && !minor_center {
        agent.captured_by = Some(station.owner);
        (
            Some(agent),
            if success {
                Outcome::SuccessCaptured
            } else {
                Outcome::Captured
            },
        )
    } else {
        (
            None,
            if success {
                Outcome::SuccessKilled
            } else {
                Outcome::Killed
            },
        )
    };
    if matches!(
        outcome,
        Outcome::Captured | Outcome::SuccessCaptured | Outcome::Killed | Outcome::SuccessKilled
    ) {
        super::counter_yield(rules, world, station.owner, agent.rank);
        super::notices::intercepted(
            world,
            station,
            actor,
            station.assignment.map(|a| a.mission),
            agent.captured_by.is_some(),
        );
    } else {
        world.spy_notice(station.owner, station.city, super::NoticeKind::EnemyEscaped);
    }
    world.record_spy_escape(
        actor,
        agent,
        station,
        outcome,
        super::history::level(agent, mission),
    );
    world.edit_spies(actor, |agents| agents[index as usize] = survivor);
    events.push(GameEvent::SpyMissionResolved {
        player: actor,
        spy: index,
        city: station.city,
        mission,
        outcome,
    });
}
