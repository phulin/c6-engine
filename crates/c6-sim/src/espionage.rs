//! Missions resolve on the owner's activation using only the gameplay RNG.
//! Spies are private assignments, never occupants of a city's military stack.
use crate::{GameEvent, economy, modifiers, progression};
use c6_core::{CityId, DistrictId, PlayerId};
use c6_rules::{Channel, CompiledRules, StockIds, TargetKind};
use c6_state::espionage::{Assignment, Mission, Spy, Station};
use c6_state::{GameState, Player, PlayerKind, WorldMut};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    Dispatch {
        spy: u16,
        city: CityId,
    },
    Operate {
        spy: u16,
        mission: Mission,
    },
    Recall {
        spy: u16,
    },
    Promote {
        spy: u16,
        promotion: c6_core::PromotionKind,
    },
    Release {
        owner: PlayerId,
        spy: u16,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Success,
    Failure,
    Escaped,
    SuccessEscaped,
    SuccessCaptured,
    SuccessKilled,
    Captured,
    Killed,
    Aborted,
}

pub fn capacity(rules: &CompiledRules, player: &Player) -> usize {
    player
        .civics
        .iter_ones()
        .filter(|&i| rules.civics.get(i).is_some_and(|c| c.grants_spy))
        .count()
}

fn district(
    ids: StockIds,
    state: &GameState,
    city: CityId,
    mission: Mission,
) -> Option<DistrictId> {
    let kind = match mission {
        Mission::DisruptRocketry => ids.spaceport,
        Mission::SabotageProduction => ids.industrial_zone,
        Mission::StealTechBoost => ids.campus,
        Mission::SiphonFunds => ids.commercial_hub,
        _ => return None,
    };
    state
        .cities()
        .get(city)?
        .districts
        .iter()
        .copied()
        .find(|&id| {
            state
                .districts()
                .get(id)
                .is_some_and(|d| d.kind == kind && d.completed && !d.pillaged)
        })
}

fn mission_allowed(
    ids: StockIds,
    state: &GameState,
    actor: PlayerId,
    station: Station,
    mission: Mission,
) -> bool {
    let Some(city) = state.cities().get(station.city) else {
        return false;
    };
    if city.owner != station.owner || state.diplomacy().get(actor, city.owner).alliance {
        return false;
    }
    if actor == city.owner {
        return mission == Mission::Counterspy;
    }
    match mission {
        Mission::Counterspy | Mission::Travel => false,
        Mission::GainSources | Mission::FomentUnrest => true,
        _ => district(ids, state, city.id, mission).is_some(),
    }
}

pub fn validate(
    ids: StockIds,
    state: &GameState,
    actor: PlayerId,
    order: Order,
) -> Result<(), &'static str> {
    let (owner, id) = match order {
        Order::Release { owner, spy } => (owner, spy),
        Order::Promote { spy, .. }
        | Order::Recall { spy }
        | Order::Operate { spy, .. }
        | Order::Dispatch { spy, .. } => (actor, spy),
    };
    let player = state.players().get(owner).ok_or("unknown player")?;
    let spy = player
        .spies
        .get(usize::from(id))
        .copied()
        .flatten()
        .ok_or("unknown spy")?;
    if let Order::Release { .. } = order {
        return (spy.captured_by == Some(actor))
            .then_some(())
            .ok_or("not your prisoner");
    }
    if spy.captured_by.is_some() {
        return Err("spy held prisoner");
    }
    if matches!(order, Order::Recall { .. }) {
        return spy.station.map(|_| ()).ok_or("already home");
    }
    if spy.station.is_some_and(|s| s.assignment.is_some()) {
        return Err("spy already on assignment");
    }
    match order {
        Order::Promote { promotion, .. } => {
            if !spy.choices.contains(promotion.index())
                || spy.promotions.contains(promotion.index())
            {
                return Err("spy promotion unavailable");
            }
        }
        Order::Dispatch { city, .. } => {
            let target = state.cities().get(city).ok_or("unknown destination")?;
            if target.owner != actor
                && (!player.discovered.contains(target.plot.index())
                    || !state.diplomacy().has_met(actor, target.owner)
                    || state.diplomacy().get(actor, target.owner).alliance
                    || !state
                        .players()
                        .get(target.owner)
                        .is_some_and(|p| p.kind == PlayerKind::Major))
            {
                return Err("unavailable destination");
            }
            if player
                .spies
                .iter()
                .flatten()
                .any(|s| s.station.is_some_and(|s| s.city == city))
            {
                return Err("already stationed there");
            }
        }
        Order::Operate { mission, .. } => {
            if !spy
                .station
                .is_some_and(|s| mission_allowed(ids, state, actor, s, mission))
            {
                return Err("invalid mission or missing district");
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn bonus(rules: &CompiledRules, state: &GameState, actor: PlayerId, channel: Channel) -> i32 {
    modifiers::sum_i32(
        rules,
        state,
        TargetKind::Player,
        channel,
        &modifiers::EvalContext::for_player(actor),
    )
}

pub(crate) fn apply(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    order: Order,
) {
    let turn = world.state().turn();
    match order {
        Order::Promote { spy, promotion } => {
            world.edit_spies(actor, |agents| {
                if let Some(s) = &mut agents[spy as usize] {
                    s.promotions.insert(promotion.index());
                    s.choices = Default::default();
                    s.rank += 1;
                }
            });
            progression::choices::selected(world, actor, promotion);
        }
        Order::Dispatch { spy, city } => {
            let owner = world.state().cities().get(city).unwrap().owner;
            world.edit_spies(actor, |agents| {
                agents[spy as usize].as_mut().unwrap().station = Some(Station {
                    city,
                    owner,
                    sources_until: 0,
                    assignment: Some(Assignment {
                        mission: Mission::Travel,
                        completes: turn + 3,
                    }),
                })
            });
        }
        Order::Operate { spy, mission } => {
            let duration = if mission == Mission::Counterspy {
                16
            } else {
                let state = world.state();
                let mut ctx = modifiers::EvalContext::for_player(actor);
                ctx.plot = state
                    .players()
                    .get(actor)
                    .and_then(|p| p.spies.get(spy as usize))
                    .and_then(|agent| agent.as_ref()?.station)
                    .and_then(|station| state.cities().get(station.city))
                    .map(|c| c.plot);
                let change = modifiers::sum_i32(
                    rules,
                    state,
                    TargetKind::Player,
                    Channel::SpyTimePercent,
                    &ctx,
                );
                (8 * (100 + change.min(0)) / 100).max(0) as u32
            };
            world.edit_spies(actor, |agents| {
                agents[spy as usize]
                    .as_mut()
                    .unwrap()
                    .station
                    .as_mut()
                    .unwrap()
                    .assignment = Some(Assignment {
                    mission,
                    completes: turn + duration,
                })
            });
        }
        Order::Recall { spy } => world.edit_spies(actor, |agents| {
            agents[spy as usize].as_mut().unwrap().station = None
        }),
        Order::Release { owner, spy } => world.edit_spies(owner, |agents| {
            agents[spy as usize].as_mut().unwrap().captured_by = None
        }),
    }
}

// Three six-sided dice. Each outcome retains at least one possible total.
fn roll(world: &mut WorldMut<'_>) -> i32 {
    let rng = world.gameplay_rng();
    3 + (rng.below(6) + rng.below(6) + rng.below(6)) as i32
}

fn result(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    rank: u8,
    s: Station,
    mission: Mission,
) -> Outcome {
    let base = match mission {
        Mission::Travel | Mission::Counterspy | Mission::GainSources => return Outcome::Success,
        Mission::SiphonFunds => 13,
        Mission::DisruptRocketry => 15,
        _ => 14,
    };
    let state = world.state();
    let counter = state
        .players()
        .get(s.owner)
        .unwrap()
        .spies
        .iter()
        .flatten()
        .find(|c| {
            c.station.is_some_and(|at| {
                at.city == s.city
                    && at.assignment.is_some_and(|a| {
                        a.mission == Mission::Counterspy && a.completes > state.turn()
                    })
            })
        })
        .map(|spy| i32::from(spy.rank));
    let needed = base
        - i32::from(rank)
        - if s.sources_until > state.turn() { 2 } else { 0 }
        - bonus(rules, state, actor, Channel::SpyOffense)
        + bonus(rules, state, s.owner, Channel::SpyDefense)
        + counter.map_or(0, |r| r + 3);
    let n = roll(world);
    if n >= needed.clamp(8, 18) {
        return Outcome::Success;
    }
    let success = n >= (needed - 2).clamp(7, 17);
    if !success {
        if n >= (needed - 3).clamp(6, 16) {
            return Outcome::Failure;
        }
        if n < (needed - 7).clamp(4, 14) {
            return Outcome::Killed;
        }
        if n < (needed - 5).clamp(5, 15) {
            return Outcome::Captured;
        }
    }
    let escape = roll(world) + i32::from(rank) - counter.unwrap_or(0);
    if escape < 8 {
        if success {
            Outcome::SuccessKilled
        } else {
            Outcome::Killed
        }
    } else if escape < 10 {
        if success {
            Outcome::SuccessCaptured
        } else {
            Outcome::Captured
        }
    } else if success {
        Outcome::SuccessEscaped
    } else {
        Outcome::Escaped
    }
}

fn reward(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    s: &mut Station,
    m: Mission,
    rank: u8,
) {
    match m {
        Mission::Travel | Mission::Counterspy => {}
        Mission::GainSources => s.sources_until = world.state().turn() + 24,
        Mission::FomentUnrest => {
            let level = i32::from(rank) + 1;
            let free = world
                .state()
                .players()
                .get(s.owner)
                .is_some_and(|p| p.kind == PlayerKind::FreeCities);
            world.edit_city(s.city, |c| {
                c.set_loyalty_q8(c.loyalty_q8() - (15 + 5 * level) * 256);
                if free {
                    crate::diplomacy::loyalty::accumulate(
                        c,
                        actor,
                        i64::from(75 + 25 * level) * 256,
                    );
                }
            });
        }
        Mission::SiphonFunds => {
            let amount = i64::from(
                economy::city_yields(rules, world.state(), s.city)
                    .gold
                    .max(0),
            ) * 8;
            let lost = amount.min(world.state().players().get(s.owner).unwrap().gold);
            world.player_mut(s.owner).unwrap().gold -= lost;
            world.player_mut(actor).unwrap().gold += lost;
        }
        Mission::StealTechBoost => {
            let count = 1 + bonus(rules, world.state(), actor, Channel::ExtraTechBoosts);
            for _ in 0..count {
                let p = world.state().players().get(actor).unwrap();
                let other = world.state().players().get(s.owner).unwrap();
                if let Some(t) = rules.techs.iter().find(|t| {
                    other.has_tech(t.kind)
                        && !p.has_tech(t.kind)
                        && !p.tech_boosts.contains(t.kind.index())
                }) {
                    progression::boost_tech(rules, world, actor, t.kind);
                } else {
                    break;
                }
            }
        }
        Mission::SabotageProduction | Mission::DisruptRocketry => {
            if let Some(id) = district(ids, world.state(), s.city, m) {
                world.edit_district(id, |d| d.pillaged = true);
                economy::queue::prioritize_repair(rules, world, s.city, id);
            }
        }
    }
}

pub fn settle(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    events: &mut Vec<GameEvent>,
) {
    let turn = world.state().turn();
    for index in 0..world.state().players().get(actor).unwrap().spies.len() {
        let Some(mut spy) = world.state().players().get(actor).unwrap().spies[index] else {
            continue;
        };
        if let Some(jailer) = spy.captured_by
            && !world.state().players().get(jailer).is_some_and(|p| p.alive)
        {
            world.edit_spies(actor, |agents| {
                agents[index] = Some(Spy {
                    captured_by: None,
                    ..spy
                })
            });
            continue;
        }
        let Some(mut s) = spy.station else { continue };
        let valid = world
            .state()
            .cities()
            .get(s.city)
            .is_some_and(|c| c.owner == s.owner)
            && !world.state().diplomacy().get(actor, s.owner).alliance;
        if !valid {
            world.edit_spies(actor, |agents| {
                agents[index].as_mut().unwrap().station = None
            });
            continue;
        }
        let Some(job) = s.assignment.filter(|j| j.completes <= turn) else {
            continue;
        };
        let mission = job.mission;
        s.assignment = None;
        let outcome = if mission == Mission::Travel
            || mission_allowed(ids, world.state(), actor, s, mission)
        {
            result(rules, world, actor, spy.rank, s, mission)
        } else {
            Outcome::Aborted
        };
        if matches!(
            outcome,
            Outcome::Success
                | Outcome::SuccessEscaped
                | Outcome::SuccessCaptured
                | Outcome::SuccessKilled
        ) {
            reward(rules, ids, world, actor, &mut s, mission, spy.rank);
            if !matches!(
                mission,
                Mission::GainSources | Mission::Travel | Mission::Counterspy
            ) {
                if spy.rank < 3
                    && spy.choices.count() == 0
                    && !matches!(outcome, Outcome::Killed | Outcome::SuccessKilled)
                {
                    spy.choices = progression::choices::spy(rules, world, actor, ids.spy);
                }
            }
        }
        let detected = matches!(
            outcome,
            Outcome::Killed
                | Outcome::Escaped
                | Outcome::Captured
                | Outcome::SuccessEscaped
                | Outcome::SuccessKilled
                | Outcome::SuccessCaptured
        );
        if detected {
            world.add_grievances(actor, s.owner, 25);
        }
        spy.station = (!detected).then_some(s);
        spy.captured_by =
            matches!(outcome, Outcome::Captured | Outcome::SuccessCaptured).then_some(s.owner);
        world.edit_spies(actor, |agents| {
            agents[index] =
                (!matches!(outcome, Outcome::Killed | Outcome::SuccessKilled)).then_some(spy)
        });
        events.push(GameEvent::SpyMissionResolved {
            player: actor,
            spy: index as u16,
            city: s.city,
            mission,
            outcome,
        });
    }
}
