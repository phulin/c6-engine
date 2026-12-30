//! An exposed mission pauses for a route order. Police draw once from
//! completed districts, favoring shorter journeys. Then the agent rolls.
use super::{Effect, Outcome, effects, heist, offer_promotion, resolution::roll, sabotage};
use crate::WorldMut;
use crate::progression;
use crate::state::{
    GameState, PlayerKind,
    espionage::{Assignment, Escape, Mission, Station},
};
use c6_core::{DistrictKind, PlayerId};
use c6_rules::CompiledRules;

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

fn police(world: &mut WorldMut<'_>, actor: PlayerId, index: u16, route: DistrictKind) -> bool {
    let rules = world.rules();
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
    let mut draw = world.draw_gameplay(total);
    for k in routes(rules, world.state(), actor, index) {
        let n = weight(k);
        if draw < n {
            return route == k;
        }
        draw -= n;
    }
    false
}

pub(super) fn resolve(world: &mut WorldMut<'_>, actor: PlayerId, index: u16, route: DistrictKind) {
    let rules = world.rules();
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
    let covered = police(world, actor, index, route);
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
                    super::reward(world, actor, station, job, agent);
                    true
                } else {
                    false
                }
            }
            Escape::Tech(t) => {
                progression::boost_tech(world, actor, t);
                true
            }
            Escape::Work(work) => heist::deliver(world, actor, work),
        };
        if promote {
            super::spy_report(world, actor, station, mission, true);
            offer_promotion(world, actor, &mut agent);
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
        super::counter_yield(world, station.owner, agent.rank);
        super::disclosure::intercepted(
            world,
            station,
            actor,
            station.assignment.map(|a| a.mission),
            agent.captured_by.is_some(),
        );
    } else {
        world.learn_spy_fact(station.owner, station.city, super::SpyFact::EnemyEscaped);
    }
    world.record_spy_escape(
        actor,
        agent,
        station,
        outcome,
        super::history::level(agent, mission),
    );
    if let Some(survivor) = survivor {
        world.set_spy_station(actor, index as usize, survivor.station);
        world.set_spy_captured_by(actor, index as usize, survivor.captured_by);
        world.set_spy_choices(actor, index as usize, survivor.choices);
        world.set_spy_escape(actor, index as usize, survivor.escape);
        world.set_spy_moves_spent(actor, index as usize, survivor.moves_spent);
    } else {
        world.remove_spy(actor, index as usize);
    }
}
