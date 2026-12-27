//! Missions resolve on the owner's activation using only the gameplay RNG.
//! Spies are private assignments, never occupants of a city's military stack.
mod escape;
mod heist;
pub use escape::routes as escape_routes;
mod partisans;
mod placement;
use placement::{district, mission_allowed};
pub(crate) use placement::{mission_site, post_plot};
mod resolution;
mod sabotage;
pub(crate) use sabotage::best_boost;
mod scandal;
use crate::{GameEvent, economy, modifiers, progression};
use c6_core::{CityId, PlayerId};
use c6_rules::{Channel, CompiledRules, SpyEffect as Effect, StockIds, TargetKind};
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
    /// Cancel the assignment at its city center. An idle spy instead
    /// travels to the capital using the normal domestic journey.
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

pub use c6_state::espionage::Outcome;
mod history;

/// Refresh known forces, including support units that count toward border warnings.
pub(crate) fn survey(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &mut crate::SimRuntime,
    actor: PlayerId,
) {
    let state = world.state();
    let Some(p) = state.players().get(actor) else {
        return;
    };
    let mut seen = std::mem::take(&mut runtime.scratch.spotted);
    seen.clear();
    seen.extend(runtime.visible_units(&p.visible).filter(|&id| {
        state.units().get(id).is_some_and(|u| {
            let def = rules.unit(u.kind);
            def.formation != c6_rules::FormationClass::Civilian
                && def.on_primary_layer()
                && crate::visibility::sees_unit(rules, state, p, u)
        })
    }));
    world.observe_armies(actor, &seen, true);
    runtime.scratch.spotted = seen;
}

pub fn capacity(rules: &CompiledRules, state: &GameState, player: &Player) -> usize {
    // Player::Espionage::ChangeSpyCapacity discards grants to minors,
    // including civics copied from the majors.
    if player.kind != PlayerKind::Major {
        return 0;
    }
    player
        .civics
        .iter_ones()
        .filter(|&i| rules.civics.get(i).is_some_and(|c| c.grants_spy))
        .count()
        + bonus(rules, state, player.id, Channel::SpyCapacity).max(0) as usize
}

pub fn validate(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    order: Order,
) -> Result<(), &'static str> {
    let id = match order {
        // A rejected prisoner exchange must not confirm the existence of
        // a foreign agent, its roster slot, or another player's prisoner.
        Order::Release { owner, spy } => {
            return state
                .players()
                .get(owner)
                .filter(|p| p.alive && p.capital.is_some())
                .and_then(|p| p.espionage.spies.get(usize::from(spy)))
                .filter(|s| s.is_some_and(|agent| agent.captured_by == Some(actor)))
                .map(|_| ())
                .ok_or("not your prisoner");
        }
        Order::Escape { spy, .. }
        | Order::Promote { spy, .. }
        | Order::Recall { spy }
        | Order::Operate { spy, .. }
        | Order::Dispatch { spy, .. } => spy,
    };
    let player = state.players().get(actor).ok_or("unknown player")?;
    let spy = player
        .espionage
        .spies
        .get(usize::from(id))
        .copied()
        .flatten()
        .ok_or("unknown spy")?;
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
    if spy.station.is_some_and(|s| s.assignment.is_some()) {
        return matches!(order, Order::Recall { .. })
            .then_some(())
            .ok_or("spy already on assignment");
    }
    // XP1 SpyTravelNewCity and Promote check CanMove. Local missions
    // check the current operation but do not require movement.
    if spy.moves_spent && !matches!(order, Order::Operate { .. }) {
        return Err("spy has no moves remaining");
    }
    match order {
        Order::Promote { promotion, .. } => {
            // The rank cap limits mission rewards. The Terracotta Army
            // can independently grant experience to an on-map master spy.
            if !spy.choices.contains(promotion.index())
                || !progression::choices::eligible(
                    rules,
                    c6_rules::UnitClass::Spy,
                    &spy.promotions,
                    promotion,
                )
            {
                return Err("spy promotion unavailable");
            }
        }
        Order::Recall { .. } => {
            if player.capital.is_none() || spy.station.is_none_or(|s| s.city == player.capital) {
                return Err("no return destination");
            }
        }
        Order::Dispatch { city, .. } => {
            let target = state.cities().get(city).ok_or("unavailable destination")?;
            if target.owner != actor
                && (!player.discovered.contains(target.plot.index())
                    || !state.diplomacy().has_met(actor, target.owner)
                    || state.same_team(actor, target.owner)
                    || state.diplomacy().get(actor, target.owner).alliance
                    || !state.players().get(target.owner).is_some_and(|p| {
                        matches!(p.kind, PlayerKind::Major | PlayerKind::CityState)
                    }))
            {
                return Err("unavailable destination");
            }
            if target.owner != actor && spy.station.is_some_and(|s| s.city == city) {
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

fn counter_yield(rules: &CompiledRules, world: &mut WorldMut<'_>, owner: PlayerId, rank: u8) {
    let science = bonus(
        rules,
        world.state(),
        owner,
        Channel::CounterspySciencePerLevel,
    );
    if science > 0 {
        let amount =
            world.state().game_speed().adjust_q8(science * 256) * (1 + i32::from(rank)) * 100 / 256;
        crate::progression::instant_science(rules, world, owner, amount);
    }
}

fn mission_duration(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    agent: Spy,
    mission: Mission,
) -> u32 {
    if matches!(mission, Mission::Counterspy | Mission::GuardDistrict(_)) {
        return state.game_speed().adjust(16) as u32;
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
    // XP2 does not mark Listening Post as Offensive. Keep cultural
    // dominance over the host but exclude empire-wide offensive reductions.
    let change = if mission == Mission::ListeningPost {
        change - bonus(rules, state, actor, Channel::SpyTimePercent)
    } else {
        change
    };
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
    state
        .game_speed()
        .adjust((turns * (100 + (change - reduction).min(0)) / 100).max(0)) as u32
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
            let rank = world.state().players().get(actor).unwrap().espionage.spies[spy as usize]
                .unwrap()
                .rank;
            crate::diplomacy::intelligence::gossip::promotion_earned(
                rules, world, actor, ids.spy, rank, promotion,
            );
            world.edit_spies(actor, |agents| {
                if let Some(s) = &mut agents[spy as usize] {
                    s.promotions.insert(promotion.index());
                    s.choices = Default::default();
                    s.rank += 1;
                    s.moves_spent = true;
                }
            });
            if rank == 2 {
                progression::ages::record_with_rules(
                    rules,
                    world,
                    actor,
                    progression::ages::Moment::MasterSpy,
                );
            }
            progression::choices::selected(world, actor, promotion);
        }
        Order::Dispatch { spy, city } => dispatch(rules, world, actor, spy, city),
        Order::Operate { spy, mission } => {
            let state = world.state();
            let agent = state.players().get(actor).unwrap().espionage.spies[spy as usize].unwrap();
            let duration = mission_duration(rules, state, actor, agent, mission);
            world.edit_spies(actor, |agents| {
                let agent = agents[spy as usize].as_mut().unwrap();
                agent.moves_spent = true;
                agent.station.as_mut().unwrap().assignment = Some(Assignment {
                    siphon: 0,
                    mission,
                    completes: turn + duration,
                })
            });
        }
        Order::Recall { spy } => {
            let player = world.state().players().get(actor).unwrap();
            let agent = player.espionage.spies[spy as usize].unwrap();
            if let Some(mut post) = agent.station.filter(|s| s.assignment.is_some()) {
                // Cancel clears the queue. Deactivate returns to the local
                // center, dropping staged loot without refunding movement.
                world.edit_spies(actor, |agents| {
                    post.assignment = None;
                    agents[spy as usize].as_mut().unwrap().station = Some(post);
                });
            } else {
                dispatch(rules, world, actor, spy, player.capital);
            }
        }
        Order::Release { owner, spy } => {
            let player = world.state().players().get(owner).unwrap();
            let name = player.espionage.spies[usize::from(spy)].unwrap().citizen;
            let first = name
                .and_then(|name| {
                    player.captives_held_by(actor).find(|&id| {
                        player.espionage.spies[usize::from(id)].unwrap().citizen == Some(name)
                    })
                })
                .unwrap_or(spy);
            return_captive(rules, world, owner, usize::from(first));
            if let Some(name) = name {
                // GetCapturedSpy picks the first matching prison record.
                // RemoveCapturedSpy and RemoveOffMapSpy erase all matches.
                world.edit_spies(owner, |agents| {
                    for entry in agents {
                        if entry.is_some_and(|a| {
                            !a.on_map()
                                && a.citizen == Some(name)
                                && (a.captured_by.is_none() || a.captured_by == Some(actor))
                        }) {
                            *entry = None;
                        }
                    }
                });
                world.remove_stranded_records(owner, name);
            }
        }
    }
}

fn dispatch(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    spy: u16,
    city: CityId,
) {
    let state = world.state();
    let turn = state.turn();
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
    let reduction = reduction.saturating_add(
        modifiers::sum_i32(
            rules,
            state,
            TargetKind::Player,
            Channel::SpyEstablishReduction,
            &modifiers::EvalContext::for_player(actor),
        )
        .clamp(0, 100) as u8,
    );
    let travel = state.game_speed().adjust(i32::from(travel)) as u32;
    let establish = if owner == actor {
        0
    } else {
        state
            .game_speed()
            .adjust(3 * i32::from(100u8.saturating_sub(reduction)) / 100) as u32
    };
    world.edit_spies(actor, |agents| {
        agents[spy as usize].as_mut().unwrap().station = Some(Station {
            city,
            owner,
            assignment: Some(Assignment {
                siphon: 0,
                mission: Mission::Travel,
                completes: turn + travel + establish,
            }),
        })
    });
}

/// Deal::Item::Captive and ReturnAllCapturedSpies build a fresh returning
/// record from the jailer's name, level and earned promotions. Unlike regular
/// travel, the record has neither the old unit ID nor unspent experience.
fn return_captive(rules: &CompiledRules, world: &mut WorldMut<'_>, owner: PlayerId, index: usize) {
    let player = world.state().players().get(owner).unwrap();
    let capital = player.capital;
    let mut returning = player.espionage.spies[index].unwrap();
    restore_promotions(rules, world, owner, returning);
    returning.captured_by = None;
    returning.moves_spent = false;
    returning.choices = Default::default();
    returning.station = Some(Station {
        city: capital,
        owner,
        assignment: None,
    });
    world.edit_spies(owner, |agents| agents[index] = Some(returning));
}

fn effects(rules: &CompiledRules, spy: Spy) -> impl Iterator<Item = Effect> + '_ {
    rules
        .promotions
        .iter()
        .filter_map(move |p| p.spy.filter(|_| spy.promotions.contains(p.kind.index())))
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
    if m.base_roll().is_some() {
        crate::progression::ages::quests::award(
            rules,
            world,
            actor,
            c6_rules::Dedication::BodyguardOfLies,
            1,
        );
    }
    match m {
        Mission::ListeningPost
        | Mission::Travel
        | Mission::Counterspy
        | Mission::GuardDistrict(_) => {}
        Mission::GainSources => world.add_spy_sources(
            actor,
            s.owner,
            s.city,
            world.state().turn() + world.state().game_speed().adjust(24) as u32,
        ),
        Mission::NeutralizeGovernor => {
            if let Some(p) = world.state().players().get(s.owner)
                && let Some(g) = p.governor_at(s.city)
            {
                world.unassign_governor(s.owner, s.city);
                // Experience starts at level one, before this mission can earn a promotion.
                let turns = world.state().game_speed().adjust(7 + i32::from(rank));
                world.edit_governors(s.owner, |gov, _| gov.neutralized[g as usize] = turns as u8);
            }
        }
        Mission::GreatWorkHeist => heist::transfer(rules, world, actor, s),
        Mission::FabricateScandal => scandal::resolve(rules, world, actor, s, rank),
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
                    *p.gold_mut() += i64::from(job.siphon) * 100;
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
        Mission::DisruptRocketry | Mission::RecruitPartisans => {
            if m == Mission::RecruitPartisans {
                partisans::spawn(rules, world, s);
                sabotage::pillage_buildings(rules, world, s.city, m);
            }
            if let Some(id) = district(rules, world.state(), s.city, m) {
                world.edit_district(id, |d| d.pillaged = true);
                economy::queue::prioritize_repair(rules, world, s.city, id);
            }
        }
    }
}

/// The roster excludes off-map records. A travelling agent is restored at
/// its destination and a captive when released by the holding player.
pub(crate) fn promote_roster(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let Some(kind) = rules
        .units
        .iter()
        .find(|u| u.flags.spy && u.earns_experience())
        .map(|u| u.kind)
    else {
        return;
    };
    let eligible: Vec<_> = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .spies_in_slot_order()
        .filter_map(|(i, spy)| (spy.choices.count() == 0).then_some(usize::from(i)))
        .collect();
    for index in eligible {
        let choices = progression::choices::spy(rules, world, actor, kind);
        world.edit_spies(actor, |agents| {
            agents[index].as_mut().unwrap().choices = choices
        });
    }
}

/// AddReturningSpy grants existing promotions without replacing a pending offer.
fn restore_promotions(rules: &CompiledRules, world: &mut WorldMut<'_>, owner: PlayerId, spy: Spy) {
    for p in spy.promotions.iter_ones() {
        let promotion = c6_core::PromotionKind::new(p as u16);
        progression::choices::selected(world, owner, promotion);
        // AddReturningSpy sets the level before GrantPromotion signals each
        // restored promotion, including when a prisoner is released.
        if spy.rank >= 2
            && let Some(unit) = rules.units.iter().find(|u| u.flags.spy)
        {
            crate::diplomacy::intelligence::gossip::promotion_earned(
                rules, world, owner, unit.kind, spy.rank, promotion,
            );
        }
    }
}

/// PlayerDefeated destroys spies on the map and OnPlayerDestroyed
/// removes this player's captives from every foreign prison. Prisoners
/// held by the defeated player return immediately, before a liberation
/// can put their former jailer back into the game.
pub(crate) fn defeated(rules: &CompiledRules, world: &mut WorldMut<'_>, defeated: PlayerId) {
    use c6_core::EntityId;
    for slot in 0..world.state().players().slot_count() {
        let owner = PlayerId::from_index(slot);
        let Some(p) = world.state().players().get(owner) else {
            continue;
        };
        if owner == defeated {
            // OnPlayerDestroyed drops the prison entries abroad. Both
            // travelers and indefinite off-map records survive revival.
            let prisoners: Vec<_> = p
                .off_map_spies()
                .iter()
                .copied()
                .filter(|&i| {
                    p.espionage.spies[usize::from(i)].is_some_and(|s| s.captured_by.is_some())
                })
                .collect();
            for i in prisoners {
                world.strand_spy_record(owner, usize::from(i));
            }
            world.edit_spies(owner, |spies| {
                for entry in spies {
                    if entry.is_some_and(|s| s.on_map() || s.captured_by.is_some()) {
                        *entry = None;
                    }
                }
            });
            continue;
        }
        let can_return = p.alive && p.capital.is_some();
        let prisoners: Vec<_> = p.captives_held_by(defeated).collect();
        for id in prisoners {
            let i = usize::from(id);
            world.strand_spy_record(owner, i);
            if can_return {
                return_captive(rules, world, owner, i);
            } else {
                world.edit_spies(owner, |spies| spies[i] = None);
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
    return_spies(rules, world, actor, events);
    let mut cursor = 0;
    while let Some((slot, instance)) = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .next_unit_instance(cursor)
    {
        cursor = slot + 1;
        if let c6_state::UnitInstance::Spy(index) = instance {
            check_operation(rules, ids, world, actor, index, events);
        }
    }
}

/// Player::Espionage returns every off-map agent before any on-map operation.
/// XP2 processes the off-map list in departure order, independent of roster ID.
pub(crate) fn return_spies(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    events: &mut Vec<GameEvent>,
) -> bool {
    let mut changed = false;
    let turn = world.state().turn();
    world.expire_spy_sources(actor);
    let away = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .off_map_spies()
        .to_vec();
    for id in away {
        let index = usize::from(id);
        let Some(mut spy) = world.state().players().get(actor).unwrap().espionage.spies[index]
        else {
            continue;
        };
        if spy.escape.is_some() {
            continue;
        }
        let Some(mut s) = spy.station else { continue };
        let Some(job) = s.assignment.filter(|a| a.mission == Mission::Travel) else {
            continue;
        };
        // TurnStartReturnSpies looks up the location afresh. Its alliance
        // check compares the stored owner to the current owner, which must
        // already be equal. A new alliance with the traveler cannot divert it.
        let state = world.state();
        let destination = spy.return_plot.and_then(|plot| {
            let city = state.cities().get(state.board().city_owner(plot)?)?;
            (city.plot == plot && city.owner == s.owner).then_some(city.id)
        });
        if destination.is_some() && job.completes > turn {
            continue;
        }
        changed = true;
        let Some(city) = destination else {
            let capital = world
                .state()
                .players()
                .get(actor)
                .map_or(CityId::NONE, |p| p.capital);
            if capital.is_some() {
                restore_promotions(rules, world, actor, spy);
            }
            spy.station = Some(Station {
                city: capital,
                owner: actor,
                assignment: None,
            });
            world.edit_spies(actor, |agents| {
                agents[index] = capital.is_some().then_some(spy)
            });
            continue;
        };
        restore_promotions(rules, world, actor, spy);
        s.city = city;
        s.assignment = None;
        spy.station = Some(s);
        world.edit_spies(actor, |agents| agents[index] = Some(spy));
        events.push(GameEvent::SpyMissionResolved {
            player: actor,
            spy: index as u16,
            city: s.city,
            mission: Mission::Travel,
            outcome: Outcome::Success,
        });
    }
    changed
}

/// Unit::Operations::TurnStartCheck runs after city settlement and transfers.
pub(crate) fn check_operation(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    index: u16,
    events: &mut Vec<GameEvent>,
) {
    let turn = world.state().turn();
    let index = usize::from(index);
    let Some(mut spy) = world.state().players().get(actor).unwrap().espionage.spies[index] else {
        return;
    };
    if spy.escape.is_some() {
        return;
    }
    // RestoreMovement precedes TurnStartCheck. A continuing operation
    // spends the move again in Update. Idle, completed and aborted
    // assignments leave the unit ready.
    let Some((mut s, job)) = spy.station.and_then(|s| Some((s, s.assignment?))) else {
        if spy.moves_spent {
            world.edit_spies(actor, |agents| {
                agents[index].as_mut().unwrap().moves_spent = false
            });
        }
        return;
    };
    let mission = job.mission;
    let valid = match mission {
        Mission::Travel => return,
        Mission::SiphonFunds
        | Mission::FomentUnrest
        | Mission::ListeningPost
        | Mission::GainSources
        | Mission::Counterspy
        | Mission::GuardDistrict(_) => true,
        Mission::SabotageProduction | Mission::DisruptRocketry | Mission::StealTechBoost => {
            sabotage::can_continue(rules, world.state(), actor, s, mission)
        }
        Mission::NeutralizeGovernor => world
            .state()
            .players()
            .get(s.owner)
            .is_some_and(|p| p.governor_at(s.city).is_some()),
        Mission::FabricateScandal => scandal::available(world.state(), actor, s.owner),
        Mission::GreatWorkHeist => heist::target(rules, world.state(), actor, s).is_some(),
        Mission::RecruitPartisans | Mission::BreachDam => {
            placement::district_ready(rules, world.state(), s.city, mission)
        }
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
        return;
    }
    spy.moves_spent = false;
    s.assignment = None;
    let outcome = if valid {
        resolution::result(rules, ids, world, actor, spy, s, mission)
    } else {
        Outcome::Aborted
    };
    let outcome = match (mission, outcome) {
        (Mission::FabricateScandal, Outcome::Captured) => Outcome::Killed,
        _ => outcome,
    };
    let escaping = matches!(outcome, Outcome::MustEscape | Outcome::SuccessMustEscape);
    let success = matches!(outcome, Outcome::Success | Outcome::SuccessMustEscape);
    let record = history::record(rules, world.state(), actor, spy, outcome);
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
    if success && (spy.escape.is_none() || spy.escape == Some(c6_state::espionage::Escape::Applied))
    {
        reward(rules, world, actor, s, job, spy.rank);
        if mission == Mission::FabricateScandal {
            crate::diplomacy::war::align_minors(rules, world, events);
            crate::diplomacy::levy::settle_with_rules(rules, world);
        }
        spy_report(world, s.owner, mission, escaping.then_some(actor));
        if mission.base_roll().is_some() {
            offer_promotion(rules, world, actor, ids, &mut spy);
        }
    }
    if let Some(mut record) = record {
        record.level = history::level(spy, mission);
        world.record_spy_mission(actor, record);
    }
    if escaping {
        world.edit_spies(actor, |agents| agents[index] = Some(spy));
        return;
    }
    let detected = matches!(outcome, Outcome::Killed | Outcome::Captured);
    if detected {
        counter_yield(rules, world, s.owner, spy.rank);
        crate::diplomacy::statements::detected(world, s.owner, actor);
    }
    if outcome == Outcome::Captured {
        capture_report(world, s.owner, actor);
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

fn capture_report(w: &mut WorldMut<'_>, host: PlayerId, actor: PlayerId) {
    use crate::diplomacy::intelligence::gossip::{Gossip, notify};
    if w.state()
        .players()
        .get(host)
        .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        notify(w, Gossip::SpyCaptured, host, Some(actor));
    }
}

/// Undetected successes deliberately leave the agent's civilization unknown.
/// Portable rewards are only reported on successful escape.
fn spy_report(w: &mut WorldMut<'_>, host: PlayerId, mission: Mission, detected: Option<PlayerId>) {
    use crate::diplomacy::intelligence::gossip::{Gossip, notify};
    if !w
        .state()
        .players()
        .get(host)
        .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        return;
    }
    let kind = match mission {
        Mission::SiphonFunds => Gossip::SiphonFunds,
        Mission::StealTechBoost => Gossip::StealTechBoost,
        Mission::RecruitPartisans => Gossip::RecruitPartisans,
        Mission::BreachDam => Gossip::BreachDam,
        Mission::SabotageProduction => Gossip::SabotageProduction,
        Mission::GreatWorkHeist => Gossip::GreatWorkHeist,
        Mission::DisruptRocketry => Gossip::DisruptRocketry,
        Mission::NeutralizeGovernor => Gossip::NeutralizeGovernor,
        Mission::FomentUnrest => Gossip::FomentUnrest,
        _ => return,
    };
    notify(w, kind, host, detected)
}
