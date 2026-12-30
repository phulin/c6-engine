//! Replay the previous seat's EndTurn, including the round wrap into Rome.
use super::*;
use crate::state::income::{CENT, TICK};
use c6_core::{BuildingKind, DistrictKind, ResourceKind, TechKind, UnitKind};
use c6_rules::GovernorKind::{self, Amani, Pingala, Victor};

fn assign(governor: GovernorKind, city: CityId) -> Command {
    Command::Progression(ProgressionOrder::AssignGovernor { governor, city })
}

fn activate(mut state: GameState, actor: PlayerId) -> (Simulator, Vec<GameEvent>) {
    let previous = if actor == ROME {
        state
            .players()
            .iter()
            .find(|(_, p)| p.kind == crate::state::PlayerKind::Barbarian)
            .unwrap()
            .0
    } else {
        ROME
    };
    state
        .world_mut(&mut crate::SimRuntime::setup())
        .set_active_player(previous);
    let mut sim = loaded(&state);
    if previous == ROME {
        sim.execute(
            ROME,
            Command::Progression(ProgressionOrder::ChooseTech {
                tech: TechKind::Mining,
            }),
        )
        .unwrap();
        sim.execute(
            ROME,
            Command::City(CityOrder::SetProduction {
                city: capital(&state, ROME),
                item: ProductionItem::Unit(UnitKind::Warrior),
            }),
        )
        .unwrap();
    }
    let mut resumed = loaded(sim.state());
    let events = sim.execute(previous, Command::EndTurn).unwrap().events;
    assert_eq!(
        resumed.execute(previous, Command::EndTurn).unwrap().events,
        events
    );
    assert_eq!(sim.state(), resumed.state());
    assert_eq!(sim.state().active_player(), actor);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    (sim, events)
}

#[test]
fn returning_pingala_misses_empire_income_but_credits_the_new_border_rate() {
    let r = stock_rules();
    for actor in [ROME, CHINA] {
        let mut state = duel();
        let city = capital(&state, actor);
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_active_player(actor);
        w.player_mut(actor).unwrap().set_governor_titles(2);
        w.assign_governor(actor, Pingala, city);
        for _ in 0..Pingala.turns_to_establish() {
            w.advance_governors(actor);
        }
        let mut sim = loaded(w.state());
        sim.execute(actor, assign(Victor, city)).unwrap();
        let mut state = sim.snapshot();
        state.world_mut(&mut context).advance_governors(actor);
        let mut sim = loaded(&state);
        sim.execute(actor, assign(Pingala, city)).unwrap();
        let mut state = sim.snapshot();
        let mut w = state.world_mut(&mut context);
        let mut p = w.player_mut(actor).unwrap();
        assert!(!p.is_established(Pingala));
        assert_eq!(p.governor_titles, 0);
        p.set_current_tech(None);
        p.set_science_overflow_precise(0);
        p.set_current_civic(None);
        p.set_culture_overflow_precise(0);
        drop(p);
        let income = |s: &GameState| economy::treasury::budget(r, s, actor, |_, _| {}).total;
        let before = income(&state);
        let mut established = state.clone();
        established.world_mut(&mut context).advance_governors(actor);
        let after = income(&established);
        assert!(after.science > before.science && after.culture > before.culture);
        let border = economy::opening_yields(
            &mut crate::modifiers::YieldBatch::new(r, &established),
            city,
        )
        .income
        .culture;
        let (sim, _) = activate(state, actor);
        let p = sim.state().players().get(actor).unwrap();
        assert!(p.is_established(Pingala));
        assert_eq!(p.science_overflow_precise(), before.science * TICK);
        assert_eq!(p.culture_overflow_precise(), before.culture * TICK);
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(
            i64::from(c.culture_stored) * CENT + i64::from(c.culture_fraction),
            border * TICK
        );
    }
}

#[test]
fn amani_establishes_after_research_and_before_luxury_sensitive_production() {
    let r = stock_rules();
    let minor = PlayerId::new(3);
    for actor in [ROME, CHINA] {
        let mut state = duel();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_active_player(actor);
        let home = capital(w.state(), actor);
        let city = capital(w.state(), minor);
        let plot = w.state().cities().get(city).unwrap().plot;
        w.set_met(actor, minor);
        visibility::reveal_capital(&mut w, actor, plot);
        w.add_envoys(actor, minor, 1);
        *w.player_mut(minor).unwrap().free_luxuries_mut() =
            vec![(ResourceKind::Jeans, 1), (ResourceKind::Toys, 1)];
        w.player_mut(actor).unwrap().set_governor_titles(1);
        w.player_mut(actor).unwrap().set_current_tech(None);
        w.player_mut(actor).unwrap().set_science_overflow_precise(0);
        let mut sim = loaded(w.state());
        sim.execute(actor, assign(Amani, city)).unwrap();
        sim.execute(
            actor,
            Command::City(CityOrder::SetProduction {
                city: home,
                item: ProductionItem::Unit(UnitKind::Warrior),
            }),
        )
        .unwrap();
        let mut state = sim.snapshot();
        for _ in 1..Amani.turns_to_establish() {
            state.world_mut(&mut context).advance_governors(actor);
        }
        assert_eq!(state.effective_envoys(actor, minor), 1);
        assert!(
            !state
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(plot.index())
        );
        let before = economy::treasury::budget(r, &state, actor, |_, _| {});
        let production = economy::city_yields(r, &state, home).production;
        let (mut sim, _) = activate(state, actor);
        let p = sim.state().players().get(actor).unwrap();
        assert_eq!(p.science_overflow_precise(), before.total.science * TICK);
        assert_eq!(sim.state().effective_envoys(actor, minor), 3);
        assert_eq!(sim.state().suzerain(minor), Some(actor));
        assert!(p.visible.contains(plot.index()));
        let c = sim.state().cities().get(home).unwrap();
        assert_eq!(c.luxury_amenities, 2);
        assert!(c.queue[0].progress > production);
        sim.execute(actor, assign(Amani, home)).unwrap();
        assert_eq!(sim.state().effective_envoys(actor, minor), 1);
        assert!(
            !sim.state()
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(plot.index())
        );
        sim.execute(actor, assign(Amani, city)).unwrap();
        assert_eq!(sim.state().effective_envoys(actor, minor), 3);
        assert!(
            sim.state()
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(plot.index())
        );
    }
}

#[test]
fn off_map_return_precedes_production_and_sabotage_follows_it() {
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(CHINA);
    let home = capital(w.state(), CHINA);
    let target = capital(w.state(), ROME);
    let minor = PlayerId::new(3);
    let destination = capital(w.state(), minor);
    for who in [ROME, minor] {
        w.set_met(CHINA, who);
        let at = w
            .state()
            .cities()
            .get(capital(w.state(), who))
            .unwrap()
            .plot;
        visibility::reveal_capital(&mut w, CHINA, at);
        recruit(&mut w, CHINA);
    }
    let center = w.state().cities().get(target).unwrap().plot;
    let b = w.state().board();
    let plot = b
        .geometry()
        .neighborhood(center, 1)
        .find(|&p| b.is_passable_land(p) && b.district(p).is_none())
        .unwrap();
    economy::complete_item(
        &mut w,
        target,
        ProductionItem::District {
            kind: DistrictKind::IndustrialZone,
            plot,
        },
    );
    economy::create_building(&mut w, target, BuildingKind::Workshop);
    economy::create_building(&mut w, target, BuildingKind::Factory);
    let mut sim = loaded(w.state());
    sim.execute(CHINA, dispatch(0, target)).unwrap();
    let due = |s: &GameState, index| {
        agent(s, CHINA, index)
            .station
            .unwrap()
            .assignment
            .unwrap()
            .completes
    };
    let mut state = sim.snapshot();
    let arrival = due(&state, 0);
    let mut w = state.world_mut(&mut context);
    w.set_turn(arrival);
    spies::settle(&mut w, CHINA, &mut vec![]);
    let mut sim = loaded(w.state());
    sim.execute(CHINA, operate(0, Mission::SabotageProduction))
        .unwrap();
    sim.execute(CHINA, dispatch(1, destination)).unwrap();
    let item = ProductionItem::Building(BuildingKind::Monument);
    sim.execute(
        CHINA,
        Command::City(CityOrder::SetProduction { city: home, item }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let turn = due(&state, 0).max(due(&state, 1));
    let mut w = state.world_mut(&mut context);
    w.set_turn(turn);
    w.add_spy_sources(CHINA, ROME, target, turn);
    w.edit_city(home, |c| c.queue[0].progress = c.queue[0].cost - 1);
    w.player_mut(CHINA).unwrap().set_gold(10000);
    *w.gameplay_rng() = seed(215, 2);
    let before = economy::treasury::budget(r, &state, CHINA, |_, _| {});
    let balance = state.players().get(CHINA).unwrap().gold_precise();
    let (sim, events) = activate(state, CHINA);
    let position = |e: GameEvent| {
        events
            .iter()
            .position(|x| x == &e)
            .unwrap_or_else(|| panic!("{events:?}"))
    };
    let resolved = |spy, city, mission| {
        position(GameEvent::SpyMissionResolved {
            player: CHINA,
            spy,
            city,
            mission,
            outcome: Outcome::Success,
        })
    };
    let production = position(GameEvent::ProductionCompleted { city: home, item });
    assert!(resolved(1, destination, Mission::Travel) < production);
    assert!(production < resolved(0, target, Mission::SabotageProduction));
    let s = sim.state();
    let p = s.players().get(CHINA).unwrap();
    assert_eq!(p.gold_precise(), balance + before.net_precise());
    assert_eq!(p.espionage.sources_until(ROME, target), 0);
    assert!(
        p.visible
            .contains(s.cities().get(destination).unwrap().plot.index())
    );
    assert_eq!(p.espionage.missions()[0].plot, plot);
    for building in [BuildingKind::Factory, BuildingKind::Workshop] {
        assert!(
            !s.cities()
                .get(target)
                .unwrap()
                .has_operating_building(building)
        );
    }
}

#[test]
fn romes_opening_research_removes_the_last_eligible_boost_before_the_spy_rolls() {
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = contact(&mut w, CHINA);
    recruit(&mut w, ROME);
    let c = w.state().cities().get(city).unwrap();
    let plot = *c
        .territory
        .iter()
        .find(|&&p| p != c.plot && w.state().board().is_passable_land(p))
        .unwrap();
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Campus,
            plot,
        },
    );
    let tech = TechKind::Mining;
    w.player_mut(CHINA).unwrap().insert_tech(tech);
    let mut sim = loaded(w.state());
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let (mut sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    sim.execute(ROME, operate(0, Mission::StealTechBoost))
        .unwrap();
    sim.execute(
        ROME,
        Command::Progression(ProgressionOrder::ChooseTech { tech }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let turn = end(&state, 0);
    let t = r.tech(tech);
    let cost = i64::from(crate::progression::scaled_research_cost(
        t.cost,
        t.era,
        state.world_era(),
    )) * CENT;
    let mut w = state.world_mut(&mut context);
    w.set_turn(turn - 1);
    w.player_mut(ROME)
        .unwrap()
        .set_tech_progress_precise(tech.index(), cost - TICK);
    assert_eq!(spies::best_boost(r, w.state(), ROME, CHINA), Some(tech));
    let (sim, events) = activate(state, ROME);
    let done = events
        .iter()
        .position(|e| *e == GameEvent::TechCompleted { player: ROME, tech })
        .unwrap();
    assert!(events[done + 1..].contains(&GameEvent::SpyMissionResolved {
        player: ROME,
        spy: 0,
        city,
        mission: Mission::StealTechBoost,
        outcome: Outcome::Aborted,
    }));
    assert!(
        agent(sim.state(), ROME, 0)
            .station
            .unwrap()
            .assignment
            .is_none()
    );
    assert!(
        sim.state()
            .players()
            .get(ROME)
            .unwrap()
            .espionage
            .missions()
            .is_empty()
    );
}

#[test]
fn neutralization_ends_on_owner_activation_and_victors_aura_starts_before_loyalty() {
    use c6_rules::GovernorPromotion::GarrisonCommander;
    let r = stock_rules();
    for actor in [ROME, CHINA] {
        let mut state = duel();
        let city = capital(&state, actor);
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_active_player(actor);
        w.player_mut(actor).unwrap().set_governor_titles(2);
        w.appoint_governor(actor, Victor);
        w.promote_governor(actor, GarrisonCommander);
        w.edit_governors(actor, |g, _| g.neutralized[Victor as usize] = 1);
        let order = assign(Victor, city);
        assert!(loaded(w.state()).validate(actor, &order).is_err());
        let (mut sim, events) = activate(state, actor);
        assert!(events.contains(&GameEvent::GovernorChanged {
            player: actor,
            event: crate::state::governors::GovernorEvent::Recovered(Victor),
        }));
        sim.execute(actor, order).unwrap();
        let mut state = sim.snapshot();
        let mut w = state.world_mut(&mut context);
        if actor == CHINA {
            w.player_mut(ROME).unwrap().set_current_tech(None);
            w.edit_city(capital(w.state(), ROME), |c| c.queue.clear());
        }
        for _ in 1..Victor.turns_to_establish() {
            w.advance_governors(actor);
        }
        let initial = 50 * 256 + 7;
        w.edit_city(city, |c| c.set_loyalty_q8(initial));
        let before = diplomacy::loyalty::loyalty_per_turn_q8(
            crate::World::from_parts(r, w.state(), &SimRuntime::rebuild(w.state())),
            city,
        );
        let (sim, _) = activate(state, actor);
        assert!(
            sim.state()
                .players()
                .get(actor)
                .unwrap()
                .is_established(Victor)
        );
        assert_eq!(
            sim.state().cities().get(city).unwrap().loyalty_q8(),
            initial + before + 4 * 256
        );
    }
}

#[test]
fn interception_rewards_the_first_local_guard_after_both_spies_return() {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = contact(&mut w, CHINA);
    recruit(&mut w, ROME);
    recruit(&mut w, CHINA);
    recruit(&mut w, CHINA);
    let center = w.state().cities().get(city).unwrap().plot;
    let b = w.state().board();
    let plot = b
        .geometry()
        .neighborhood(center, 1)
        .find(|&p| {
            b.is_passable_land(p) && b.district(p).is_none() && b.natural_wonder(p).is_none()
        })
        .unwrap();
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Campus,
            plot,
        },
    );
    let campus = w.state().board().district(plot).unwrap();
    let mut sim = loaded(w.state());
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let (arrived, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    let mut state = arrived.snapshot();
    state.world_mut(&mut context).set_active_player(CHINA);
    let mut sim = loaded(&state);
    for id in [1, 0] {
        sim.execute(CHINA, dispatch(id, city)).unwrap();
    }
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.set_turn(20);
    spies::settle(&mut w, CHINA, &mut vec![]);
    let mut sim = loaded(w.state());
    sim.execute(CHINA, operate(0, Mission::Counterspy)).unwrap();
    sim.execute(CHINA, operate(1, Mission::GuardDistrict(campus)))
        .unwrap();
    let mut state = sim.snapshot();
    state.world_mut(&mut context).set_active_player(ROME);
    let mut sim = loaded(&state);
    sim.execute(ROME, operate(0, Mission::FomentUnrest))
        .unwrap();
    let (caught, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    assert_eq!(agent(caught.state(), CHINA, 1).choices.count(), 3);
    assert_eq!(agent(caught.state(), CHINA, 0).choices.count(), 0);
    assert_eq!(
        caught
            .state()
            .players()
            .get(CHINA)
            .unwrap()
            .espionage
            .missions()[0]
            .plot,
        plot
    );
}

#[test]
fn live_unit_cursor_skips_earlier_replacements_and_visits_later_transfers() {
    use crate::state::UnitInstance;
    for (actor, other) in [(ROME, CHINA), (CHINA, ROME)] {
        let mut state = duel();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let plot = w
            .state()
            .cities()
            .get(capital(w.state(), actor))
            .unwrap()
            .plot;
        recruit(&mut w, actor);
        let early = spawn_unit(&mut w, actor, UnitKind::Scout, plot, None);
        let current = spawn_unit(&mut w, actor, UnitKind::Warrior, plot, None);
        let late = spawn_unit(&mut w, actor, UnitKind::Builder, plot, None);
        let incoming = spawn_unit(&mut w, other, UnitKind::Scout, plot, None);
        let mut cursor = 0;
        while let Some((slot, entry)) = w
            .state()
            .players()
            .get(actor)
            .unwrap()
            .next_unit_instance(cursor)
        {
            cursor = slot + 1;
            if entry == UnitInstance::Unit(current) {
                break;
            }
        }
        w.transfer_unit(late, other);
        w.remove_unit(early);
        let replacement = spawn_unit(&mut w, actor, UnitKind::Scout, plot, None);
        w.transfer_unit(incoming, actor);
        let tail = spawn_unit(&mut w, actor, UnitKind::Warrior, plot, None);
        let sim = loaded(w.state());
        let p = sim.state().players().get(actor).unwrap();
        assert!(
            p.unit_instances()
                .any(|entry| entry == UnitInstance::Unit(replacement))
        );
        assert!(
            !p.unit_instances()
                .any(|entry| entry == UnitInstance::Unit(late))
        );
        let mut after = vec![];
        while let Some((slot, entry)) = p.next_unit_instance(cursor) {
            cursor = slot + 1;
            after.push(entry);
        }
        assert_eq!(
            after,
            [UnitInstance::Unit(incoming), UnitInstance::Unit(tail)]
        );
    }
}

#[test]
fn hold_expires_at_round_end_even_without_healing_except_for_fortified_ai() {
    use crate::MovementOrder;
    use crate::state::StandingOrder;
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(ROME).unwrap().set_human_difficulty(None);
    let home = capital(w.state(), ROME);
    let center = w.state().cities().get(home).unwrap().plot;
    let ready = spawn_unit(&mut w, ROME, UnitKind::Warrior, center, None);
    let spent = spawn_unit(&mut w, ROME, UnitKind::Warrior, center, None);
    let sentry = spawn_unit(&mut w, ROME, UnitKind::Warrior, center, None);
    for unit in [ready, spent, sentry] {
        w.edit_unit(unit, |u| {
            u.hp = 60;
            u.acted_this_turn = unit == spent;
            u.eligible_to_heal = unit != spent;
            u.fortified_turns = u8::from(unit == sentry);
        });
    }
    let mut sim = loaded(w.state());
    for unit in [ready, spent, sentry] {
        sim.execute(ROME, Command::Movement(MovementOrder::SkipUnit { unit }))
            .unwrap();
    }
    let (sim, _) = activate(sim.snapshot(), CHINA);
    assert_eq!(sim.state().units().get(ready).unwrap().hp, 60);
    assert_eq!(
        sim.state().units().get(ready).unwrap().standing_order,
        StandingOrder::Skip
    );
    let (sim, _) = activate(sim.snapshot(), ROME);
    let unit = |id| sim.state().units().get(id).unwrap();
    assert_eq!(unit(spent).hp, 60);
    assert!(unit(ready).hp > 60 && unit(sentry).hp > 60);
    assert_eq!(unit(ready).standing_order, StandingOrder::None);
    assert_eq!(unit(spent).standing_order, StandingOrder::None);
    assert_eq!(unit(sentry).standing_order, StandingOrder::Skip);
}
mod deaths;

#[test]
fn hurricane_wakes_a_fortified_guard_while_a_wounded_spy_heals_then_leaves_the_submerged_post() {
    use crate::climate::coast;
    use crate::state::{
        StandingOrder,
        disasters::{Occurrence, Storm},
    };
    use c6_core::PlotId;
    use c6_rules::disasters::{Severity, Source};
    let r = stock_rules();
    let mut state = duel();
    let city = capital(&state, ROME);
    let plot = PlotId::new(784);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    coast::claim(&mut w, city, plot);
    w.player_mut(ROME).unwrap().insert_tech(TechKind::Writing);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Campus,
            plot,
        },
    );
    let district = w.state().board().district(plot).unwrap();
    recruit(&mut w, ROME);
    let mut sim = loaded(w.state());
    sim.execute(ROME, operate(0, Mission::GuardDistrict(district)))
        .unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.edit_spies(ROME, |agents| agents[0].as_mut().unwrap().damage = 40);
    let sentry = spawn_unit(&mut w, ROME, UnitKind::Warrior, plot, None);
    w.edit_unit(sentry, |u| {
        u.fortified_turns = 2;
        u.standing_order = StandingOrder::Fortify;
    });
    let mut event = Occurrence::new(w.state().turn(), Source::Hurricane, Severity::Extreme, plot);
    event.end_turn += 3;
    w.edit_climate(|c| {
        let history = c.disasters.history.len();
        c.disasters.history.push(event);
        c.disasters.storms.push(Storm {
            history,
            active: true,
            turn_end_plots: vec![plot],
            affected: vec![],
            name: None,
        });
    });
    let (sim, events) = activate(state, ROME);
    let state = sim.state();
    let report = events
        .iter()
        .find_map(|e| match e {
            GameEvent::Disaster(e) if e.source == Source::Hurricane => Some(e),
            _ => None,
        })
        .unwrap();
    assert_eq!(report, &state.climate().disasters.history[0]);
    let soldier = state.units().get(sentry).unwrap();
    assert!((41..=60).contains(&soldier.hp));
    assert_eq!(
        (soldier.standing_order, soldier.fortified_turns),
        (StandingOrder::None, 2)
    );
    let spy = agent(state, ROME, 0);
    assert_eq!(spy.damage, 25);
    assert_eq!(spies::post_plot(r, state, spy.station.unwrap()), Some(plot));
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    let zone = w.state().board().lowland(plot).unwrap();
    coast::apply(&mut w, zone.flood_phase());
    assert!(w.state().districts().get(district).unwrap().pillaged);
    assert_eq!(agent(w.state(), ROME, 0), spy);
    coast::apply(&mut w, zone.submerge_phase());
    let mut sim = loaded(w.state());
    let spy = agent(sim.state(), ROME, 0);
    assert_eq!(spy.damage, 25);
    assert!(spy.station.unwrap().assignment.is_none());
    assert_eq!(
        spies::post_plot(r, sim.state(), spy.station.unwrap()),
        Some(sim.state().cities().get(city).unwrap().plot)
    );
    sim.execute(ROME, operate(0, Mission::Counterspy)).unwrap();
}

#[test]
fn governor_defense_logistics_starts_after_collection_and_ends_on_removal() {
    use crate::state::governors::GovernorEvent::*;
    use c6_rules::GovernorPromotion::DefenseLogistics;
    let r = stock_rules();
    let mut state = duel();
    let city = capital(&state, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let center = w.state().cities().get(city).unwrap().plot;
    let mine = w
        .state()
        .cities()
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&p| p != center && w.state().board().is_passable_land(p))
        .unwrap();
    w.set_resource(center, ResourceKind::Iron);
    w.set_resource(mine, ResourceKind::Iron);
    w.set_improvement(mine, c6_core::ImprovementKind::Mine);
    w.player_mut(CHINA)
        .unwrap()
        .insert_revealed_resource(ResourceKind::Iron);
    w.player_mut(CHINA).unwrap().set_governor_titles(3);
    w.assign_governor(CHINA, Victor, city);
    w.promote_governor(CHINA, DefenseLogistics);
    for _ in 1..Victor.turns_to_establish() {
        w.advance_governors(CHINA);
    }
    let amount = |s: &GameState| {
        economy::stockpile::accumulation(r, s, s.players().get(CHINA).unwrap())
            [ResourceKind::Iron.index()]
    };
    assert_eq!(amount(&state), 4);
    let (mut sim, events) = activate(state, CHINA);
    assert!(events.contains(&GameEvent::GovernorChanged {
        player: CHINA,
        event: Established(Victor, city)
    }));
    assert_eq!(
        sim.state()
            .players()
            .get(CHINA)
            .unwrap()
            .strategic_amount(ResourceKind::Iron),
        4
    );
    assert_eq!(amount(sim.state()), 6);
    let report = sim.execute(CHINA, assign(Pingala, city)).unwrap();
    assert!(report.events.contains(&GameEvent::GovernorChanged {
        player: CHINA,
        event: Removed(Victor, city)
    }));
    assert_eq!(amount(sim.state()), 4);
    sim.execute(CHINA, assign(Victor, city)).unwrap();
    let mut s = loaded(sim.state()).snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_improvement_pillaged(mine, true);
    assert_eq!(amount(w.state()), 3);
    w.neutralize_governor(CHINA, city, 7);
    assert_eq!(amount(w.state()), 2);
    assert!(
        !w.state()
            .players()
            .get(CHINA)
            .unwrap()
            .is_established(Victor)
    );
}
