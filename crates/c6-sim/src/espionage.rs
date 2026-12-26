//! Missions resolve on the owner's activation using only the gameplay RNG.
//! Spies are private assignments, never occupants of a city's military stack.
mod escape;
mod heist;
pub use escape::routes as escape_routes;
mod sabotage;
mod scandal;
use crate::{GameEvent, economy, modifiers, progression};
use c6_core::{CityId, DistrictId, PlayerId};
use c6_rules::{Channel, CompiledRules, DistrictRole, SpyEffect as Effect, StockIds, TargetKind};
use c6_state::espionage::{Assignment, Mission, Spy, Station};
use c6_state::{GameState, Player, PlayerKind, WorldMut};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    Escape {
        spy: u16,
        route: c6_core::DistrictKind,
    },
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
    MustEscape,
    SuccessMustEscape,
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

pub fn capacity(rules: &CompiledRules, state: &GameState, player: &Player) -> usize {
    player
        .civics
        .iter_ones()
        .filter(|&i| rules.civics.get(i).is_some_and(|c| c.grants_spy))
        .count()
        + bonus(rules, state, player.id, Channel::SpyCapacity).max(0) as usize
}

fn district(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
    mission: Mission,
) -> Option<DistrictId> {
    let role = match mission {
        Mission::BreachDam => DistrictRole::Dam,
        Mission::DisruptRocketry => DistrictRole::Spaceport,
        Mission::SabotageProduction => DistrictRole::IndustrialZone,
        Mission::StealTechBoost => DistrictRole::Campus,
        Mission::SiphonFunds => DistrictRole::CommercialHub,
        Mission::GreatWorkHeist => DistrictRole::TheaterSquare,
        _ => return None,
    };
    let first = state
        .cities()
        .get(city)?
        .districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
        .find(|d| rules.district(d.kind).role == role)?;
    let eligible = match mission {
        Mission::DisruptRocketry | Mission::BreachDam => first.completed && !first.pillaged,
        Mission::StealTechBoost => true,
        _ => first.completed,
    };
    eligible.then_some(first.id)
}

fn mission_allowed(
    rules: &CompiledRules,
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
        return match mission {
            Mission::Counterspy => state.fallout(city.plot) == 0,
            Mission::GuardDistrict(id) => state
                .districts()
                .get(id)
                .is_some_and(|d| d.city == city.id && d.completed && state.fallout(d.plot) == 0),
            _ => false,
        };
    }
    // Contamination applies to every instance of the required district type.
    // Missions have their own turn-start checks once the spy has begun work.
    if let Some(target) =
        district(rules, state, city.id, mission).and_then(|id| state.districts().get(id))
        && city
            .districts
            .iter()
            .filter_map(|&id| state.districts().get(id))
            .any(|d| d.kind == target.kind && state.fallout(d.plot) > 0)
    {
        return false;
    }
    match mission {
        Mission::Counterspy | Mission::GuardDistrict(_) | Mission::Travel => false,
        Mission::NeutralizeGovernor => {
            state.fallout(city.plot) == 0
                && state.players().get(city.owner).is_some_and(|p| {
                    p.kind != PlayerKind::CityState && p.governor_at(city.id).is_some()
                })
        }
        Mission::GainSources => {
            state.players().get(actor).is_some_and(|p| {
                p.espionage.sources_until(station.owner, station.city) <= state.turn()
            }) && state.fallout(city.plot) == 0
        }
        Mission::ListeningPost | Mission::FomentUnrest => {
            state.fallout(city.plot) == 0
                && state
                    .players()
                    .get(city.owner)
                    .is_some_and(|p| p.kind != PlayerKind::CityState)
        }
        Mission::SabotageProduction
        | Mission::DisruptRocketry
        | Mission::StealTechBoost
        | Mission::SiphonFunds => {
            if state
                .players()
                .get(city.owner)
                .is_none_or(|p| p.kind == PlayerKind::CityState)
                || district(rules, state, city.id, mission).is_none()
            {
                return false;
            }
            sabotage::can_continue(rules, state, actor, station, mission)
        }
        Mission::GreatWorkHeist => heist::target(rules, state, actor, station).is_some(),
        Mission::FabricateScandal => scandal::available(state, actor, city.owner),
        _ => district(rules, state, city.id, mission).is_some(),
    }
}

pub fn validate(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    order: Order,
) -> Result<(), &'static str> {
    let (owner, id) = match order {
        Order::Release { owner, spy } => (owner, spy),
        Order::Escape { spy, .. }
        | Order::Promote { spy, .. }
        | Order::Recall { spy }
        | Order::Operate { spy, .. }
        | Order::Dispatch { spy, .. } => (actor, spy),
    };
    let player = state.players().get(owner).ok_or("unknown player")?;
    let spy = player
        .espionage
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
    if let Order::Escape { route, .. } = order {
        return escape_routes(rules, state, actor, id)
            .any(|k| k == route)
            .then_some(())
            .ok_or("escape route unavailable");
    }
    if spy.escape.is_some() {
        return Err("choose an escape route");
    }
    if spy.station.is_some_and(|s| {
        s.assignment
            .is_some_and(|job| job.mission == Mission::Travel)
    }) {
        return Err("spy in transit");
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
                    || !state.players().get(target.owner).is_some_and(|p| {
                        matches!(p.kind, PlayerKind::Major | PlayerKind::CityState)
                    }))
            {
                return Err("unavailable destination");
            }
            if player
                .espionage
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
                .is_some_and(|s| mission_allowed(rules, state, actor, s, mission))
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

fn mission_duration(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    agent: Spy,
    mission: Mission,
) -> u32 {
    if matches!(mission, Mission::Counterspy | Mission::GuardDistrict(_)) {
        return 16;
    }
    let mut ctx = modifiers::EvalContext::for_player(actor);
    ctx.plot = agent
        .station
        .and_then(|station| state.cities().get(station.city))
        .map(|c| c.plot);
    let change = modifiers::sum_i32(
        rules,
        state,
        TargetKind::Player,
        Channel::SpyTimePercent,
        &ctx,
    );
    let reduction = effects(rules, agent)
        .filter_map(|e| match e {
            Effect::MissionReduction(n) if mission.linguist_applies() => Some(i32::from(n)),
            _ => None,
        })
        .sum::<i32>();
    let turns = if mission == Mission::FabricateScandal {
        16
    } else {
        8
    };
    (turns * (100 + (change - reduction).min(0)) / 100).max(0) as u32
}

pub(crate) fn apply(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    order: Order,
    events: &mut Vec<GameEvent>,
) {
    let turn = world.state().turn();
    match order {
        Order::Escape { spy, route } => {
            escape::resolve(rules, ids, world, actor, spy, route, events)
        }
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
            let state = world.state();
            let target = state.cities().get(city).unwrap();
            let owner = target.owner;
            let travel = target
                .districts
                .iter()
                .filter_map(|&id| state.districts().get(id))
                .filter(|d| d.completed)
                .filter_map(|d| rules.district(d.kind).spy_travel_turns)
                .min()
                .unwrap_or(100);
            let agent = state.players().get(actor).unwrap().espionage.spies[spy as usize].unwrap();
            let reduction = effects(rules, agent)
                .find_map(|e| {
                    if let Effect::EstablishReduction(n) = e {
                        Some(n)
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            let establish = if owner == actor {
                0
            } else {
                3 * u32::from(100u8.saturating_sub(reduction)) / 100
            };
            world.edit_spies(actor, |agents| {
                agents[spy as usize].as_mut().unwrap().station = Some(Station {
                    city,
                    owner,
                    assignment: Some(Assignment {
                        siphon: 0,
                        mission: Mission::Travel,
                        completes: turn + u32::from(travel) + establish,
                    }),
                })
            });
        }
        Order::Operate { spy, mission } => {
            let state = world.state();
            let agent = state.players().get(actor).unwrap().espionage.spies[spy as usize].unwrap();
            let duration = mission_duration(rules, state, actor, agent, mission);
            world.edit_spies(actor, |agents| {
                agents[spy as usize]
                    .as_mut()
                    .unwrap()
                    .station
                    .as_mut()
                    .unwrap()
                    .assignment = Some(Assignment {
                    siphon: 0,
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

fn effects(rules: &CompiledRules, spy: Spy) -> impl Iterator<Item = Effect> + '_ {
    rules
        .promotions
        .iter()
        .filter_map(move |p| p.spy.filter(|_| spy.promotions.contains(p.kind.index())))
}

fn home_bonus(rules: &CompiledRules, player: &Player, offensive: bool) -> i32 {
    player
        .espionage
        .spies
        .iter()
        .flatten()
        .filter(|spy| {
            spy.station.is_some_and(|s| {
                s.owner == player.id && !s.assignment.is_some_and(|a| a.mission == Mission::Travel)
            })
        })
        .flat_map(|&spy| effects(rules, spy))
        .map(|e| match e {
            Effect::GlobalOffense(n) if offensive => i32::from(n),
            Effect::GlobalDefense(n) if !offensive => i32::from(n),
            _ => 0,
        })
        .sum()
}

// XP2 chooses a weighted result in ascending order with a single RNG draw.
// The cumulative distribution is the number of ordered 3d6 rolls at or below n.
fn roll(world: &mut WorldMut<'_>) -> i32 {
    const CDF: [u32; 16] = [
        1, 4, 10, 20, 35, 56, 81, 108, 135, 160, 181, 196, 206, 212, 215, 216,
    ];
    let draw = world.gameplay_rng().below(216);
    3 + CDF.partition_point(|&n| n <= draw) as i32
}

fn result(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    spy: Spy,
    s: Station,
    mission: Mission,
) -> Outcome {
    let Some(base) = mission.base_roll() else {
        return Outcome::Success;
    };
    let state = world.state();
    let Some(city) = state.cities().get(s.city) else {
        return Outcome::Aborted;
    };
    let target = district(rules, state, s.city, mission)
        .and_then(|id| state.districts().get(id))
        .map_or(city.plot, |d| d.plot);
    let Some(defender) = state.players().get(s.owner) else {
        return Outcome::Aborted;
    };
    let counter = defender
        .espionage
        .spies
        .iter()
        .flatten()
        .find_map(|&agent| {
            let at = agent.station?;
            let assignment = at.assignment?;
            let post = match assignment.mission {
                Mission::GuardDistrict(id) => state.districts().get(id)?.plot,
                Mission::Counterspy => state.cities().get(at.city)?.plot,
                _ => return None,
            };
            let adjacent = state.board().geometry().distance(post, target) < 2;
            let entire_city = at.city == s.city
                && effects(rules, agent).any(|e| matches!(e, Effect::Surveillance(_)));
            (adjacent || entire_city).then_some((agent, adjacent))
        });
    let offense = effects(rules, spy)
        .map(|e| match e {
            Effect::Offensive(m, n) if m == mission => i32::from(n),
            _ => 0,
        })
        .sum::<i32>();
    let defense = counter.map_or(0, |(agent, adjacent)| {
        i32::from(agent.rank)
            + 3
            + effects(rules, agent)
                .map(|e| match e {
                    Effect::Counter(n) if mission.seduction_applies() => i32::from(n),
                    Effect::Surveillance(n) if adjacent => i32::from(n),
                    _ => 0,
                })
                .sum::<i32>()
    });
    let needed = base
        - i32::from(spy.rank)
        - offense
        - if state
            .players()
            .get(actor)
            .is_some_and(|p| p.espionage.sources_until(s.owner, s.city) > state.turn())
        {
            2
        } else {
            0
        }
        - bonus(rules, state, actor, Channel::SpyOffense)
        - home_bonus(rules, state.players().get(actor).unwrap(), true)
        + bonus(rules, state, s.owner, Channel::SpyDefense)
        + home_bonus(rules, defender, false)
        + defense;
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
    if success {
        Outcome::SuccessMustEscape
    } else {
        Outcome::MustEscape
    }
}

fn reward(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    s: Station,
    job: Assignment,
    rank: u8,
) {
    let m = job.mission;
    match m {
        Mission::ListeningPost
        | Mission::Travel
        | Mission::Counterspy
        | Mission::GuardDistrict(_) => {}
        Mission::GainSources => {
            world.add_spy_sources(actor, s.owner, s.city, world.state().turn() + 24)
        }
        Mission::NeutralizeGovernor => {
            if let Some(mut p) = world.player_mut(s.owner)
                && let Some(g) = p.governor_at(s.city)
            {
                p.unassign_governor(s.city);
                // Experience starts at level one, before this mission can earn a promotion.
                p.governors.neutralized[g as usize] = 6 + rank + 1;
            }
        }
        Mission::GreatWorkHeist => heist::transfer(rules, world, actor, s),
        Mission::FabricateScandal => scandal::resolve(world, actor, s, rank),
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
            if job.siphon > 0 {
                if let Some(mut p) = world.player_mut(actor) {
                    p.gold += i64::from(job.siphon) * 100;
                }
                world.edit_city(s.city, |city| city.siphoned_gold += job.siphon);
            }
        }
        Mission::StealTechBoost => {
            let count = 1 + bonus(rules, world.state(), actor, Channel::ExtraTechBoosts);
            for _ in 0..count {
                let Some(tech) = sabotage::best_boost(rules, world.state(), actor, s.owner) else {
                    break;
                };
                progression::boost_tech(rules, world, actor, tech);
            }
        }
        Mission::BreachDam => {
            if let Some(id) = district(rules, world.state(), s.city, m) {
                crate::disasters::breach_dam(rules, world, id);
            }
        }
        Mission::SabotageProduction => sabotage::pillage_buildings(rules, world, s.city, m),
        Mission::DisruptRocketry => {
            if let Some(id) = district(rules, world.state(), s.city, m) {
                world.edit_district(id, |d| d.pillaged = true);
                economy::queue::prioritize_repair(rules, world, s.city, id);
            }
        }
    }
}

fn offer_promotion(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    ids: StockIds,
    spy: &mut Spy,
) {
    if spy.rank < 3 && spy.choices.count() == 0 {
        spy.choices = progression::choices::spy(rules, world, actor, ids.spy);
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
    world.expire_spy_sources(actor);
    for index in 0..world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .espionage
        .spies
        .len()
    {
        let Some(mut spy) = world.state().players().get(actor).unwrap().espionage.spies[index]
        else {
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
        if spy.escape.is_some() {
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
        let Some(job) = s.assignment else {
            continue;
        };
        let mission = job.mission;
        let valid = match mission {
            Mission::Travel | Mission::SiphonFunds => true,
            Mission::SabotageProduction | Mission::DisruptRocketry | Mission::StealTechBoost => {
                sabotage::can_continue(rules, world.state(), actor, s, mission)
            }
            Mission::FabricateScandal
            | Mission::NeutralizeGovernor
            | Mission::GreatWorkHeist
            | Mission::BreachDam => mission_allowed(rules, world.state(), actor, s, mission),
            _ if job.completes > turn => continue,
            _ => mission_allowed(rules, world.state(), actor, s, mission),
        };
        if job.completes > turn && valid {
            if mission == Mission::SiphonFunds {
                // TurnStartCheck resamples the full duration, even if a time
                // modifier changed after the end turn was set. A gain of one
                // gold or a falling yield leaves the recorded payout alone.
                let duration = mission_duration(rules, world.state(), actor, spy, mission) as i32;
                let gold = economy::city_yields(rules, world.state(), s.city).gold / 100;
                let amount = (gold + 1) * duration;
                if amount - job.siphon >= 2 {
                    s.assignment = Some(Assignment {
                        siphon: amount,
                        ..job
                    });
                    spy.station = Some(s);
                    world.edit_spies(actor, |agents| agents[index] = Some(spy));
                }
            }
            continue;
        }
        s.assignment = None;
        let outcome = if valid {
            result(rules, world, actor, spy, s, mission)
        } else {
            Outcome::Aborted
        };
        let outcome = match (mission, outcome) {
            (Mission::FabricateScandal, Outcome::Captured) => Outcome::Killed,
            _ => outcome,
        };
        let escaping = matches!(outcome, Outcome::MustEscape | Outcome::SuccessMustEscape);
        let success = matches!(outcome, Outcome::Success | Outcome::SuccessMustEscape);
        if escaping {
            spy.escape = Some(escape::pending(
                rules,
                world.state(),
                actor,
                s,
                job,
                success,
            ));
            events.push(GameEvent::SpyEscapeRequired {
                player: actor,
                spy: index as u16,
                city: s.city,
                mission,
                success,
            });
        }
        if success
            && (spy.escape.is_none() || spy.escape == Some(c6_state::espionage::Escape::Applied))
        {
            reward(rules, world, actor, s, job, spy.rank);
            if mission.base_roll().is_some() {
                offer_promotion(rules, world, actor, ids, &mut spy);
            }
        }
        if escaping {
            world.add_grievances(actor, s.owner, 25);
            world.edit_spies(actor, |agents| agents[index] = Some(spy));
            continue;
        }
        let detected = matches!(outcome, Outcome::Killed | Outcome::Captured);
        if detected {
            world.add_grievances(actor, s.owner, 25);
        }
        spy.station = (!detected).then_some(s);
        spy.captured_by = matches!(outcome, Outcome::Captured).then_some(s.owner);
        world.edit_spies(actor, |agents| {
            agents[index] = (outcome != Outcome::Killed).then_some(spy)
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
