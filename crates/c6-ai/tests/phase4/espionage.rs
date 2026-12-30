use c6_core::{BuildingKind, DistrictKind, TechKind, UnitKind};
#[path = "espionage/duel_intelligence.rs"]
mod duel_intelligence;
use super::*;
use c6_sim::DiplomacyOrder;
use c6_sim::espionage::{self, Order, Outcome};
use c6_sim::state::{ProductionItem, espionage::Mission};

pub(super) fn training() -> (Simulator, CityId) {
    training_at_speed(c6_rules::GameSpeed::Standard)
}

pub(super) fn training_at_speed(speed: c6_rules::GameSpeed) -> (Simulator, CityId) {
    let rules = stock_rules();
    scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
        let home = found(w, A, 2);
        let target = found(w, B, 16);
        w.set_met(A, B);
        let p = w.player_mut(A).unwrap();
        p.civics
            .insert(c6_core::CivicKind::DiplomaticService.index());
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(plot(16).index());
        });
        let spy = ProductionItem::Unit(UnitKind::Spy);
        assert!(economy::can_produce(rules, w.state(), home, spy).is_ok());
        economy::complete_item(w, home, spy);
        assert!(economy::can_produce(rules, w.state(), home, spy).is_err());
        economy::complete_item(
            w,
            target,
            ProductionItem::District {
                kind: DistrictKind::IndustrialZone,
                plot: plot(15),
            },
        );
        w.add_city_building(target, BuildingKind::Workshop);
        w.add_city_building(target, BuildingKind::Factory);
        w.edit_city(target, |c| {
            c.building_plots.extend([
                (BuildingKind::Workshop, plot(15)),
                (BuildingKind::Factory, plot(15)),
            ])
        });
        target
    })
}

pub(super) fn advance(mut s: GameState, turn: u32) -> (Simulator, Vec<Notice>) {
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.runtime_mut().collect_notices_for(A);
    w.set_turn(turn);
    espionage::settle(&mut w, A);
    let events = w.runtime_mut().take_notices();
    c6_sim::visibility::refresh_all(&mut w);
    (Simulator::from_snapshot(s), events)
}

pub(super) fn operate(mission: Mission) -> Command {
    Command::Espionage(Order::Operate { spy: 0, mission })
}

#[test]
fn private_roster_travel_sources_and_recall() {
    let (mut sim, city) = training();
    assert_eq!(sim.state().units().len(), 0);
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    assert!(sim.execute(A, operate(Mission::GainSources)).is_err());
    let (sim, events) = advance(sim.snapshot(), 7);
    assert!(events.is_empty());
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(16))
    );
    let (mut sim, _) = advance(sim.snapshot(), 8);
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(16))
    );
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .iter_visible_foreign_units()
            .count(),
        0
    );
    assert!(sim.execute(A, operate(Mission::Counterspy)).is_err());
    sim.execute(A, operate(Mission::GainSources)).unwrap();
    let (mut sim, _) = advance(sim.snapshot(), 16);
    assert_eq!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .espionage
            .sources_until(B, city),
        40
    );
    sim.execute(A, Command::Espionage(Order::Recall { spy: 0 }))
        .unwrap();
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(16))
    );
    assert_eq!(completion(&sim), 20);
    let (mut sim, _) = advance(sim.snapshot(), 20);
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (mut returned, _) = advance(sim.snapshot(), 27);
    assert!(returned.execute(A, operate(Mission::GainSources)).is_err());
    let (mut expired, _) = advance(returned.snapshot(), 40);
    assert_eq!(
        expired
            .state()
            .players()
            .get(A)
            .unwrap()
            .espionage
            .sources_until(B, city),
        0
    );
    expired.execute(A, operate(Mission::GainSources)).unwrap();
}

#[test]
fn sabotage_revalidates_target_and_resumes_deterministically() {
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (mut sim, _) = advance(sim.snapshot(), 8);
    sim.execute(A, operate(Mission::SabotageProduction))
        .unwrap();
    let d = sim.state().board().district(plot(15)).unwrap();
    let mut interrupted = sim.snapshot();
    for building in [BuildingKind::Factory, BuildingKind::Workshop] {
        interrupted
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .pillage_building(city, building);
    }
    let (after, events) = advance(interrupted, 9);
    assert!(matches!(
        &events[..],
        [Notice::SpyMissionResolved {
            outcome: Outcome::Aborted,
            ..
        }]
    ));
    assert_eq!(after.state().rng(), sim.state().rng());
    let mut found_success = false;
    for seed in 0..32 {
        let mut state = sim.snapshot();
        *state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .gameplay_rng() = c6_core::StockRng::from_seed(seed);
        let save = serde_json::to_vec(&state).unwrap();
        let (a, events) = advance(state, 16);
        let (b, restored) = advance(serde_json::from_slice(&save).unwrap(), 16);
        assert_eq!(events, restored);
        assert_eq!(a.state(), b.state());
        assert!(!a.state().districts().get(d).unwrap().pillaged);
        let c = a.state().cities().get(city).unwrap();
        if !c.has_operating_building(BuildingKind::Workshop) {
            assert!(!c.has_operating_building(BuildingKind::Factory));
            assert!(c.has_operating_building(BuildingKind::Palace));
            found_success = true;
            break;
        }
    }
    assert!(found_success);
}

#[test]
fn dominance_halves_operations_in_the_target_civilization() {
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (sim, _) = advance(sim.snapshot(), 8);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(B).unwrap().set_lifetime_culture(10_000);
    w.player_mut(A).unwrap().cumulative_tourism[B.index()] = 400;
    c6_sim::progression::culture::settle_tourism(&mut w, A);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, operate(Mission::GainSources)).unwrap();
    let station = sim.state().players().get(A).unwrap().espionage.spies[0]
        .unwrap()
        .station
        .unwrap();
    assert_eq!(station.assignment.unwrap().completes, 12);
}

#[test]
fn spy_promotion_proposals_are_drawn_at_success_and_survive_reload() {
    let r = stock_rules();
    for unlimited in [false, true] {
        let (mut sim, city) = training();
        sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
            .unwrap();
        let (mut sim, _) = advance(sim.snapshot(), 8);
        sim.execute(A, operate(Mission::SabotageProduction))
            .unwrap();
        let mut state = sim.snapshot();
        if unlimited {
            state
                .world_mut(&mut c6_sim::SimRuntime::setup())
                .player_mut(A)
                .unwrap()
                .active_policies_mut()
                .push(
                    r.policies
                        .iter()
                        .find(|p| p.key == "future_counter_science")
                        .unwrap()
                        .kind,
                );
        }
        let sim = (0..128)
            .find_map(|seed| {
                let mut s = state.clone();
                *s.world_mut(&mut c6_sim::SimRuntime::setup()).gameplay_rng() =
                    c6_core::StockRng::from_seed(seed);
                let (result, events) = advance(s, 16);
                matches!(
                    events.first(),
                    Some(Notice::SpyMissionResolved {
                        outcome: Outcome::Success,
                        ..
                    })
                )
                .then_some(result)
            })
            .unwrap();
        let offers = sim
            .rules()
            .promotions
            .iter()
            .map(|p| p.kind)
            .filter(|&promotion| {
                PlayerView::from_simulator(&sim, A)
                    .unwrap()
                    .can_order_spy(c6_sim::espionage::Order::Promote { spy: 0, promotion })
            })
            .collect::<Vec<_>>();
        assert_eq!(offers.len(), if unlimited { 17 } else { 3 });
        let mut restored = Simulator::from_snapshot(
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap(),
        );
        assert!(
            restored
                .rules()
                .promotions
                .iter()
                .map(|p| p.kind)
                .filter(|&promotion| PlayerView::from_simulator(&restored, A)
                    .unwrap()
                    .can_order_spy(c6_sim::espionage::Order::Promote { spy: 0, promotion }))
                .eq(offers.iter().copied())
        );
        let command = Command::Espionage(Order::Promote {
            spy: 0,
            promotion: offers[0],
        });
        restored.execute(A, command.clone()).unwrap();
        assert!(restored.validate(A, &command).is_err());
        let spy = restored.state().players().get(A).unwrap().espionage.spies[0].unwrap();
        assert_eq!(spy.rank, 1);
        assert!(spy.promotions.contains(offers[0].index()));
    }
}

fn promotion(key: &str) -> usize {
    stock_rules()
        .promotions
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind
        .index()
}

pub(super) fn completion(sim: &Simulator) -> u32 {
    sim.state().players().get(A).unwrap().espionage.spies[0]
        .unwrap()
        .station
        .unwrap()
        .assignment
        .unwrap()
        .completes
}

pub(super) fn roll_seed(range: std::ops::Range<u32>) -> c6_core::StockRng {
    (0..10000)
        .map(c6_core::StockRng::from_seed)
        .find(|&rng| range.contains(&rng.clone().below(216)))
        .unwrap()
}

#[test]
fn travel_uses_fastest_completed_district_and_linguist_reaches_expansion_missions() {
    let (sim, city) = training();
    for (disguise, expected) in [(false, 6), (true, 3)] {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        economy::complete_item(
            &mut w,
            city,
            ProductionItem::District {
                kind: DistrictKind::Harbor,
                plot: plot(17),
            },
        );
        w.edit_spies(A, |spies| {
            let spy = spies[0].as_mut().unwrap();
            spy.promotions.insert(promotion("spy_linguist"));
            if disguise {
                spy.promotions.insert(promotion("spy_disguise"));
            }
        });
        let mut sim = Simulator::from_snapshot(state);
        sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
            .unwrap();
        assert_eq!(completion(&sim), expected);
        let (mut sim, _) = advance(sim.snapshot(), expected);
        let mut other = Simulator::from_snapshot(sim.snapshot());
        sim.execute(A, operate(Mission::GainSources)).unwrap();
        assert_eq!(completion(&sim), expected + 6);
        other.execute(A, operate(Mission::FomentUnrest)).unwrap();
        assert_eq!(completion(&other), expected + 6);
    }
}

#[test]
fn governor_mission_aborts_on_departure_and_blocks_reassignment_until_recovery() {
    use c6_rules::GovernorKind::Victor;
    use c6_sim::diplomacy::loyalty::{apply_assign_governor, can_assign_governor};
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (mut sim, _) = advance(sim.snapshot(), 8);
    assert!(
        sim.execute(A, operate(Mission::NeutralizeGovernor))
            .is_err()
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    apply_assign_governor(&mut w, B, Victor, city);
    w.edit_spies(A, |spies| {
        let spy = spies[0].as_mut().unwrap();
        spy.rank = 1;
        spy.promotions.insert(promotion("spy_license_to_kill"));
    });
    // Eleven succeeds at rank one only with the two-level mission bonus.
    *w.gameplay_rng() = roll_seed(108..135);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, operate(Mission::NeutralizeGovernor))
        .unwrap();
    let mut departed = sim.snapshot();
    departed.world_mut(&mut context).unassign_governor(B, city);
    let (aborted, events) = advance(departed, 9);
    assert!(matches!(
        &events[..],
        [Notice::SpyMissionResolved {
            outcome: Outcome::Aborted,
            ..
        }]
    ));
    assert_eq!(aborted.state().rng(), sim.state().rng());
    let (sim, events) = advance(sim.snapshot(), 16);
    assert!(matches!(
        events
            .iter()
            .filter(|e| matches!(e, Notice::SpyMissionResolved { .. }))
            .collect::<Vec<_>>()
            .as_slice(),
        [Notice::SpyMissionResolved {
            outcome: Outcome::Success,
            ..
        }]
    ));
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut state: GameState = bincode::deserialize(&bytes).unwrap();
    let mut w = state.world_mut(&mut context);
    for remaining in (1..=8).rev() {
        let p = w.state().players().get(B).unwrap();
        assert!(p.governor_at(city).is_none() && p.has_governor(Victor));
        assert_eq!(p.governors.neutralized[Victor as usize], remaining);
        assert!(p.governors.need_tick(&p.governor_assignments));
        assert!(can_assign_governor(w.state(), B, Victor, city).is_err());
        w.advance_governors(B);
    }
    assert!(can_assign_governor(w.state(), B, Victor, city).is_ok());
}

#[test]
fn guard_district_changes_the_weighted_result_for_the_same_draw() {
    use c6_sim::state::espionage::{Spy, Station};
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (mut sim, _) = advance(sim.snapshot(), 8);
    sim.execute(A, operate(Mission::SabotageProduction))
        .unwrap();
    let id = sim.state().board().district(plot(15)).unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    *w.gameplay_rng() = roll_seed(181..196); // total of fourteen
    w.edit_spies(B, |spies| {
        spies.push(Some(Spy {
            station: Some(Station {
                city,
                owner: B,
                assignment: None,
            }),
            ..Default::default()
        }))
    });
    w.set_active_player(B);
    let mut defense = Simulator::from_snapshot(s.clone());
    defense
        .execute(B, operate(Mission::GuardDistrict(id)))
        .unwrap();
    let (_, plain) = advance(s, 16);
    let (_, guarded) = advance(defense.snapshot(), 16);
    assert!(matches!(
        &plain[..],
        [Notice::SpyMissionResolved {
            outcome: Outcome::Success,
            ..
        }]
    ));
    assert!(matches!(
        &guarded[..],
        [Notice::SpyMissionResolved {
            outcome: Outcome::Failure,
            ..
        }]
    ));
}

#[test]
fn scandal_strips_the_largest_rival_delegations_and_changes_suzerainty() {
    use PlayerKind::{CityState, Major};
    let minor = PlayerId::new(3);
    let (mut sim, city) = scenario(&[Major, Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 8);
        found(w, C, 14);
        let city = found(w, minor, 20);
        w.set_met(A, minor);
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(plot(20).index());
        });
        w.edit_spies(A, |agents| agents.push(Some(Default::default())));
        w.add_envoys(A, minor, 4);
        w.add_envoys(B, minor, 5);
        w.add_envoys(C, minor, 4);
        city
    });
    assert_eq!(sim.state().suzerain(minor), Some(B));
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (mut sim, _) = advance(sim.snapshot(), 8);
    assert!(sim.execute(A, operate(Mission::FomentUnrest)).is_err());
    sim.execute(A, operate(Mission::FabricateScandal)).unwrap();
    assert_eq!(completion(&sim), 24);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    *state.world_mut(&mut context).gameplay_rng() = roll_seed(160..181);
    let mut interrupted = state.clone();
    for player in [B, C] {
        interrupted
            .world_mut(&mut context)
            .remove_envoys(player, minor, 5);
    }
    let (_, events) = advance(interrupted, 9);
    assert!(matches!(
        &events[..],
        [Notice::SpyMissionResolved {
            outcome: Outcome::Aborted,
            ..
        }]
    ));
    let (sim, events) = advance(state, 24);
    assert!(matches!(
        &events[..],
        [Notice::SpyMissionResolved {
            outcome: Outcome::Success,
            ..
        }]
    ));
    assert_eq!(
        [A, B, C].map(|p| sim.state().diplomacy().get(p, minor).envoys_sent),
        [4, 3, 3]
    );
    assert_eq!(sim.state().suzerain(minor), Some(A));
}

fn heist() -> (Simulator, CityId, CityId) {
    use c6_sim::state::works::{Slot, Work};
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (sim, _) = advance(sim.snapshot(), 8);
    let home = sim.state().players().get(A).unwrap().capital;
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::TheaterSquare,
            plot: plot(17),
        },
    );
    w.add_city_building(city, BuildingKind::Amphitheater);
    w.edit_works(city, |works| {
        for (building, index, creator) in [
            (BuildingKind::Palace, 0, 90),
            (BuildingKind::Amphitheater, 1, 91),
            (BuildingKind::Amphitheater, 0, 92),
        ] {
            works.push(Work {
                relic: None,
                authorship: None,
                artifact: None,
                kind: c6_rules::WorkKind::Writing,
                creator: UnitId::new(creator),
                slot: Slot {
                    city,
                    venue: c6_sim::state::works::Venue::Building(building),
                    index,
                },
                movable_on: 60,
            });
        }
    });
    (Simulator::from_snapshot(s), home, city)
}

#[test]
fn heist_uses_theater_slot_order_and_preserves_creator_and_cooldown() {
    let (mut sim, home, city) = heist();
    sim.execute(A, operate(Mission::GreatWorkHeist)).unwrap();
    let mut state = sim.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = roll_seed(196..216);
    let (sim, events) = advance(state, 16);
    assert!(matches!(
        events.as_slice(),
        [Notice::SpyMissionResolved {
            outcome: Outcome::Success,
            ..
        }]
    ));
    let stolen = &sim.state().cities().get(home).unwrap().works;
    assert_eq!(stolen.len(), 1);
    assert_eq!(stolen[0].creator, UnitId::new(92));
    assert_eq!(stolen[0].movable_on, 60);
    assert_eq!(
        stolen[0].slot.venue,
        c6_sim::state::works::Venue::Building(BuildingKind::Palace)
    );
    assert_eq!(stolen[0].slot.city, home);
    let left = &sim.state().cities().get(city).unwrap().works;
    assert_eq!(left.len(), 2);
    assert!(left.iter().all(|work| work.creator != UnitId::new(92)));
}

#[test]
fn heist_rechecks_source_and_destination_before_consuming_rng() {
    let (mut sim, home, city) = heist();
    sim.execute(A, operate(Mission::GreatWorkHeist)).unwrap();
    for close_source in [true, false] {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if close_source {
            w.edit_works(city, |works| {
                works.retain(|work| {
                    work.slot.venue == c6_sim::state::works::Venue::Building(BuildingKind::Palace)
                })
            });
        } else {
            w.edit_works(home, |works| {
                works.push(c6_sim::state::works::Work {
                    relic: None,
                    authorship: None,
                    artifact: None,
                    kind: c6_rules::WorkKind::Music,
                    creator: UnitId::new(80),
                    slot: c6_sim::state::works::Slot {
                        city: home,
                        venue: c6_sim::state::works::Venue::Building(BuildingKind::Palace),
                        index: 0,
                    },
                    movable_on: 0,
                })
            });
        }
        let (mut after, events) = advance(state, 9);
        assert!(matches!(
            events.as_slice(),
            [Notice::SpyMissionResolved {
                outcome: Outcome::Aborted,
                ..
            }]
        ));
        assert_eq!(after.state().rng(), sim.state().rng());
        assert!(after.execute(A, operate(Mission::GreatWorkHeist)).is_err());
    }
}

#[test]
fn listening_posts_add_levels_during_the_assignment_and_only_the_advantage_affects_combat() {
    use c6_rules::Leader;
    use c6_sim::combat::{CombatTarget, evaluate_unit_strength};
    let rules = stock_rules();
    let (mut sim, target) = training();
    sim.execute(
        A,
        Command::Espionage(Order::Dispatch {
            spy: 0,
            city: target,
        }),
    )
    .unwrap();
    let (sim, _) = advance(sim.snapshot(), 8);
    for (leader, rank, printing, post, levels, strength) in [
        (None, 0, false, false, 1, 0),
        (None, 1, false, false, 1, 0),
        (None, 2, false, false, 2, 3),
        (Some(Leader::Catherine), 2, true, false, 4, 9),
        (Some(Leader::GenghisKhan), 2, false, true, 3, 12),
        (Some(Leader::GenghisKhan), 3, true, true, 4, 18),
    ] {
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let unit = spawn(&mut w, A, UnitKind::Warrior, 7);
        let enemy = spawn(&mut w, B, UnitKind::Warrior, 8);
        w.player_mut(A).unwrap().leader = leader;
        if printing {
            w.player_mut(A)
                .unwrap()
                .techs
                .insert(TechKind::Printing.index());
        }
        w.player_mut(B)
            .unwrap()
            .techs
            .insert(TechKind::Printing.index());
        if post {
            w.edit_city(target, |c| {
                c.trading_posts.insert(A.index());
            });
        }
        w.edit_spies(A, |spies| spies[0].as_mut().unwrap().rank = rank);
        let mut sim = Simulator::from_snapshot(s);
        sim.execute(A, operate(Mission::ListeningPost)).unwrap();
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.has_met(B)
                .then(
                    || c6_sim::diplomacy::intelligence::sources(sim.rules(), sim.state(), A, B)
                        .level()
                ),
            Some(levels)
        );
        assert_eq!(completion(&sim), 16);
        let score = |id, opp, attacking| {
            evaluate_unit_strength(
                sim.world(),
                id,
                attacking,
                AttackMode::Melee,
                Some(CombatTarget::Unit(opp)),
                plot(7),
                plot(8),
            )
        };
        assert_eq!(
            score(unit, enemy, true),
            i32::from(rules.unit(UnitKind::Warrior).melee) + strength
        );
        assert_eq!(
            score(enemy, unit, false),
            i32::from(rules.unit(UnitKind::Warrior).melee)
        );
        let (after, _) = advance(sim.snapshot(), 16);
        assert_eq!(after.state().rng(), sim.state().rng());
        let p = after.state().players().get(A).unwrap();
        assert_eq!(p.espionage.spies[0].unwrap().choices.count(), 0);
        assert_eq!(
            PlayerView::from_simulator(&after, A)
                .unwrap()
                .has_met(B)
                .then(|| c6_sim::diplomacy::intelligence::sources(
                    after.rules(),
                    after.state(),
                    A,
                    B
                )
                .level()),
            Some(levels - if rank >= 2 { 2 } else { 1 })
        );
    }
}

#[test]
fn flying_squadron_castles_grant_and_intelligence_agency_use_distinct_capacity_sources() {
    let rules = stock_rules();
    let (sim, home) = scenario(&[PlayerKind::Major; 2], |w| {
        w.player_mut(A).unwrap().leader = Some(c6_rules::Leader::Catherine);
        let home = found(w, A, 2);
        found(w, B, 16);
        home
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let capacity =
        |w: &WorldMut| espionage::capacity(rules, w.state(), w.state().players().get(A).unwrap());
    assert_eq!(capacity(&w), 0);
    w.player_mut(A)
        .unwrap()
        .set_current_tech(Some(TechKind::Castles));
    assert_eq!(
        c6_sim::progression::credit_science(&mut w, A, 200000),
        Some(TechKind::Castles)
    );
    assert_eq!(capacity(&w), 1);
    let agency = rules
        .buildings
        .iter()
        .find(|b| b.key == "gov_spies")
        .unwrap()
        .kind;
    economy::complete_item(&mut w, home, ProductionItem::Building(agency));
    assert_eq!(capacity(&w), 2);
    let agents = &w.state().players().get(A).unwrap().espionage.spies;
    assert_eq!(agents.len(), 2);
    assert!(
        agents
            .iter()
            .flatten()
            .all(|agent| agent.rank == 0 && agent.choices.count() == 3)
    );
    w.pillage_building(home, agency);
    assert_eq!(capacity(&w), 1);
    economy::complete_item(&mut w, home, ProductionItem::RepairBuilding(agency));
    assert_eq!(capacity(&w), 2);
    assert_eq!(w.state().players().get(A).unwrap().espionage.spies.len(), 2);
}

#[path = "espionage/districts.rs"]
mod districts;

#[test]
fn army_reports_refresh_visible_units_and_expire_on_the_twenty_second_activation() {
    let (mut sim, (known, hidden)) = scenario(
        &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
        |w| {
            found(w, A, 2);
            found(w, B, 10);
            found(w, C, 20);
            (
                spawn(w, C, UnitKind::Warrior, 12),
                spawn(w, C, UnitKind::Archer, 19),
            )
        },
    );
    sim.execute(A, Command::EndTurn).unwrap();
    let reports = sim.state().players().get(B).unwrap().espionage.armies();
    assert!(reports.iter().any(|r| r.unit == known && r.age == 0));
    assert!(!reports.iter().any(|r| r.unit == hidden));
    let mut state: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.observe_armies(B, &[known, known], true);
    w.remove_unit(known);
    for _ in 0..21 {
        w.observe_armies(B, &[], true);
    }
    let reports = w.state().players().get(B).unwrap().espionage.armies();
    assert_eq!(
        reports
            .iter()
            .filter(|r| r.unit == known && r.age == 21)
            .count(),
        1
    );
    w.observe_armies(B, &[], true);
    assert!(
        w.state()
            .players()
            .get(B)
            .unwrap()
            .espionage
            .armies()
            .is_empty()
    );
}

#[test]
fn unit_combat_reveals_the_attacker_to_the_defenders_military_records() {
    let (mut sim, attacker) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        w.set_war(A, B, true);
        spawn(w, B, UnitKind::Warrior, 11);
        spawn(w, A, UnitKind::Warrior, 10)
    });
    attack(&mut sim, attacker, 11);
    let reports = sim.state().players().get(B).unwrap().espionage.armies();
    assert!(
        reports
            .iter()
            .any(|r| r.owner == A && r.unit == attacker && r.kind == UnitKind::Warrior)
    );
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .forget_army(A);
    assert!(
        state
            .players()
            .get(B)
            .unwrap()
            .espionage
            .armies()
            .is_empty()
    );
}
#[path = "espionage/partisans.rs"]
mod partisans;

#[test]
fn bodyguard_of_lies_uses_age_for_time_or_successful_mission_score() {
    for golden in [false, true] {
        let (sim, city) = training();
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_age(A, |p| {
                p.dedications
                    .insert(c6_rules::Dedication::BodyguardOfLies as usize);
                p.age = if golden {
                    c6_rules::Age::Golden
                } else {
                    c6_rules::Age::Dark
                };
            });
        let mut sim = Simulator::from_snapshot(state);
        sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
            .unwrap();
        let arrival = if golden { 5 } else { 8 };
        assert_eq!(completion(&sim), arrival);
        let (mut sim, _) = advance(sim.snapshot(), arrival);
        sim.execute(A, operate(Mission::SabotageProduction))
            .unwrap();
        let end = arrival + if golden { 6 } else { 8 };
        assert_eq!(completion(&sim), end);
        let mut state = sim.snapshot();
        *state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .gameplay_rng() = roll_seed(215..216);
        let (after, events) = advance(state, end);
        assert!(
            events.iter().any(|e| matches!(
                e,
                Notice::SpyMissionResolved {
                    outcome: Outcome::Success,
                    ..
                }
            )),
            "{events:?}"
        );
        assert_eq!(
            after.state().players().get(A).unwrap().ages.era_score,
            u32::from(!golden)
        );
    }
}

#[test]
fn peacetime_interception_enables_a_warning_and_redeployment_can_break_the_promise() {
    use super::pacts::reload;
    use c6_sim::state::diplomacy::PromiseKind::Espionage;
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (mut sim, _) = advance(sim.snapshot(), 8);
    sim.execute(A, operate(Mission::SabotageProduction))
        .unwrap();
    for (roll, war, result) in [
        (0..1, false, Outcome::Killed),
        (20..35, false, Outcome::Captured),
        (0..1, true, Outcome::Killed),
    ] {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        *w.gameplay_rng() = roll_seed(roll);
        w.player_mut(B).unwrap().diplomatic_favor = 30;
        if war {
            w.set_war(A, B, true);
        }
        let (after, events) = advance(state, 16);
        assert!(
            events
                .iter()
                .any(|e| matches!(e,Notice::SpyMissionResolved {outcome,..} if *outcome==result))
        );
        assert_eq!(
            after.state().diplomacy().promise(B, A, Espionage).incursion,
            (!war).then_some(16)
        );
        if war {
            continue;
        }
        let mut sim = reload(&after, B, 17);
        sim.execute(
            B,
            Command::Diplomacy(DiplomacyOrder::RequestPromise {
                target: A,
                kind: Espionage,
            }),
        )
        .unwrap();
        let mut sim = reload(&sim, A, 17);
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::AnswerPromise {
                requester: B,
                kind: Espionage,
                accept: true,
            }),
        )
        .unwrap();
        assert!(
            sim.state()
                .diplomacy()
                .promise(B, A, Espionage)
                .promise
                .unwrap()
                .accepted
        );
        assert_eq!(sim.state().diplomacy().get(A, B).grievances, 0);

        if result == Outcome::Captured {
            // Release and redeploy the same agent during the 30-turn window.
            let mut sim = reload(&sim, B, 18);
            sim.execute(B, Command::Espionage(Order::Release { owner: A, spy: 0 }))
                .unwrap();
            let mut sim = reload(&sim, A, 18);
            sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
                .unwrap();
            let (mut sim, _) = advance(sim.snapshot(), 26);
            sim.execute(A, operate(Mission::SabotageProduction))
                .unwrap();
            let mut state = sim.snapshot();
            *state
                .world_mut(&mut c6_sim::SimRuntime::setup())
                .gameplay_rng() = roll_seed(0..1);
            let (sim, _) = advance(state, 34);
            let status = sim.state().diplomacy().promise(B, A, Espionage);
            assert_eq!(status.incursion, Some(34));
            assert!(status.promise.unwrap().broken);
            assert_eq!(sim.state().diplomacy().get(A, B).grievances, 100);
        }
    }
}
