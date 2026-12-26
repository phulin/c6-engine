use super::*;
use c6_sim::espionage::{self, Order, Outcome};
use c6_state::{ProductionItem, espionage::Mission};

fn training() -> (Simulator, CityId) {
    let (rules, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let target = found(w, B, 16);
        w.set_met(A, B);
        let mut p = w.player_mut(A).unwrap();
        p.civics
            .insert(rules.unit(ids.spy).prereq_civic.unwrap().index());
        drop(p);
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(plot(16).index());
        });
        let spy = ProductionItem::Unit(ids.spy);
        let rt = SimRuntime::rebuild(w.state());
        assert!(economy::can_produce(rules, w.state(), home, spy).is_ok());
        economy::complete_item(rules, w, &rt, home, spy);
        assert!(economy::can_produce(rules, w.state(), home, spy).is_err());
        economy::complete_item(
            rules,
            w,
            &rt,
            target,
            ProductionItem::District {
                kind: ids.industrial_zone,
                plot: plot(15),
            },
        );
        w.add_city_building(target, ids.workshop);
        w.add_city_building(target, ids.factory);
        target
    })
}

fn advance(mut s: GameState, turn: u32) -> (Simulator, Vec<GameEvent>) {
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let (rules, ids) = stock_rules();
    let mut events = vec![];
    w.set_turn(turn);
    espionage::settle(rules, ids, &mut w, A, &mut events);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(rules, &mut w, &mut rt);
    (
        Simulator::from_snapshot(s).with_runtime_verification(true),
        events,
    )
}

fn operate(mission: Mission) -> Command {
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
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (mut returned, _) = advance(sim.snapshot(), 23);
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
    let ids = stock_rules().1;
    for building in [ids.factory, ids.workshop] {
        interrupted
            .world_mut(&mut DeltaLog::new())
            .pillage_building(city, building);
    }
    let (after, events) = advance(interrupted, 9);
    assert!(matches!(
        &events[..],
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Aborted,
            ..
        }]
    ));
    assert_eq!(after.state().rng(), sim.state().rng());
    let mut found_success = false;
    for seed in 0..32 {
        let mut state = sim.snapshot();
        *state.world_mut(&mut DeltaLog::new()).gameplay_rng() = c6_core::Rng::from_seed(seed);
        let save = serde_json::to_vec(&state).unwrap();
        let (a, events) = advance(state, 16);
        let (b, restored) = advance(serde_json::from_slice(&save).unwrap(), 16);
        assert_eq!(events, restored);
        assert_eq!(a.state(), b.state());
        assert!(!a.state().districts().get(d).unwrap().pillaged);
        let c = a.state().cities().get(city).unwrap();
        if !c.has_operating_building(ids.workshop) {
            assert!(!c.has_operating_building(ids.factory));
            assert!(c.has_operating_building(ids.palace));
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
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.player_mut(B).unwrap().lifetime_culture = 10_000;
    w.player_mut(A).unwrap().cumulative_tourism[B.index()] = 400;
    c6_sim::progression::culture::settle_tourism(sim.rules(), &mut w, A);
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
    let (r, _) = stock_rules();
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
                .world_mut(&mut DeltaLog::new())
                .player_mut(A)
                .unwrap()
                .active_policies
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
                *s.world_mut(&mut DeltaLog::new()).gameplay_rng() = c6_core::Rng::from_seed(seed);
                let (result, events) = advance(s, 16);
                matches!(
                    events.first(),
                    Some(GameEvent::SpyMissionResolved {
                        outcome: Outcome::Success,
                        ..
                    })
                )
                .then_some(result)
            })
            .unwrap();
        let offers = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .spy_promotions(0)
            .collect::<Vec<_>>();
        assert_eq!(offers.len(), if unlimited { 17 } else { 3 });
        let mut restored = Simulator::from_snapshot(
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap(),
        );
        assert!(
            PlayerView::from_simulator(&restored, A)
                .unwrap()
                .spy_promotions(0)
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
        .0
        .promotions
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind
        .index()
}

fn completion(sim: &Simulator) -> u32 {
    sim.state().players().get(A).unwrap().espionage.spies[0]
        .unwrap()
        .station
        .unwrap()
        .assignment
        .unwrap()
        .completes
}

fn roll_seed(range: std::ops::Range<u32>) -> c6_core::Rng {
    (0..10000)
        .map(c6_core::Rng::from_seed)
        .find(|&rng| range.contains(&rng.clone().below(216)))
        .unwrap()
}

#[test]
fn travel_uses_fastest_completed_district_disguise_and_mission_specific_linguist() {
    let (sim, city) = training();
    let (rules, ids) = stock_rules();
    for (disguise, expected) in [(false, 6), (true, 3)] {
        let mut state = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        economy::complete_item(
            rules,
            &mut w,
            sim.runtime(),
            city,
            ProductionItem::District {
                kind: ids.harbor,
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
        assert_eq!(completion(&other), expected + 8);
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
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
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
    departed
        .world_mut(&mut log)
        .player_mut(B)
        .unwrap()
        .unassign_governor(city);
    let (aborted, events) = advance(departed, 9);
    assert!(matches!(
        &events[..],
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Aborted,
            ..
        }]
    ));
    assert_eq!(aborted.state().rng(), sim.state().rng());
    let (sim, events) = advance(sim.snapshot(), 16);
    assert!(matches!(
        &events[..],
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Success,
            ..
        }]
    ));
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut state: GameState = bincode::deserialize(&bytes).unwrap();
    let mut w = state.world_mut(&mut log);
    for remaining in (1..=8).rev() {
        let p = w.state().players().get(B).unwrap();
        assert!(p.governor_at(city).is_none() && p.has_governor(Victor));
        assert_eq!(p.governors.neutralized[Victor as usize], remaining);
        assert!(p.governors.need_tick(&p.governor_assignments));
        assert!(can_assign_governor(w.state(), B, Victor, city).is_err());
        w.player_mut(B).unwrap().advance_governors();
    }
    assert!(can_assign_governor(w.state(), B, Victor, city).is_ok());
}

#[test]
fn guard_district_changes_the_weighted_result_for_the_same_draw() {
    use c6_state::espionage::{Spy, Station};
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (mut sim, _) = advance(sim.snapshot(), 8);
    sim.execute(A, operate(Mission::SabotageProduction))
        .unwrap();
    let id = sim.state().board().district(plot(15)).unwrap();
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Success,
            ..
        }]
    ));
    assert!(matches!(
        &guarded[..],
        [GameEvent::SpyMissionResolved {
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
    let mut log = DeltaLog::new();
    *state.world_mut(&mut log).gameplay_rng() = roll_seed(160..181);
    let mut interrupted = state.clone();
    for player in [B, C] {
        interrupted
            .world_mut(&mut log)
            .remove_envoys(player, minor, 5);
    }
    let (_, events) = advance(interrupted, 9);
    assert!(matches!(
        &events[..],
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Aborted,
            ..
        }]
    ));
    let (sim, events) = advance(state, 24);
    assert!(matches!(
        &events[..],
        [GameEvent::SpyMissionResolved {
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
    use c6_state::works::{Slot, Work};
    let (rules, ids) = stock_rules();
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (sim, _) = advance(sim.snapshot(), 8);
    let home = sim.state().players().get(A).unwrap().capital;
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    economy::complete_item(
        rules,
        &mut w,
        sim.runtime(),
        city,
        ProductionItem::District {
            kind: ids.theater_square,
            plot: plot(17),
        },
    );
    w.add_city_building(city, ids.amphitheater);
    w.edit_works(city, |works| {
        for (building, index, creator) in [
            (ids.palace, 0, 90),
            (ids.amphitheater, 1, 91),
            (ids.amphitheater, 0, 92),
        ] {
            works.push(Work {
                kind: c6_rules::WorkKind::Writing,
                creator: UnitId::new(creator),
                slot: Slot {
                    city,
                    building,
                    index,
                },
                movable_on: 60,
            });
        }
    });
    (
        Simulator::from_snapshot(s).with_runtime_verification(true),
        home,
        city,
    )
}

#[test]
fn heist_uses_theater_slot_order_and_preserves_creator_and_cooldown() {
    let (mut sim, home, city) = heist();
    sim.execute(A, operate(Mission::GreatWorkHeist)).unwrap();
    let mut state = sim.snapshot();
    *state.world_mut(&mut DeltaLog::new()).gameplay_rng() = roll_seed(196..216);
    let (sim, events) = advance(state, 16);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Success,
            ..
        }]
    ));
    let stolen = &sim.state().cities().get(home).unwrap().works;
    assert_eq!(stolen.len(), 1);
    assert_eq!(stolen[0].creator, UnitId::new(92));
    assert_eq!(stolen[0].movable_on, 60);
    assert_eq!(stolen[0].slot.building, stock_rules().1.palace);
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
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let ids = stock_rules().1;
        if close_source {
            w.edit_works(city, |works| {
                works.retain(|work| work.slot.building == ids.palace)
            });
        } else {
            w.edit_works(home, |works| {
                works.push(c6_state::works::Work {
                    kind: c6_rules::WorkKind::Music,
                    creator: UnitId::new(80),
                    slot: c6_state::works::Slot {
                        city: home,
                        building: ids.palace,
                        index: 0,
                    },
                    movable_on: 0,
                })
            });
        }
        let (mut after, events) = advance(state, 9);
        assert!(matches!(
            events.as_slice(),
            [GameEvent::SpyMissionResolved {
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
    let (rules, ids) = stock_rules();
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
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let unit = spawn(&mut w, A, ids.warrior, 7);
        let enemy = spawn(&mut w, B, ids.warrior, 8);
        w.player_mut(A).unwrap().leader = leader;
        if printing {
            w.player_mut(A).unwrap().techs.insert(ids.printing.index());
        }
        w.player_mut(B).unwrap().techs.insert(ids.printing.index());
        if post {
            w.edit_city(target, |c| {
                c.trading_posts.insert(A.index());
            });
        }
        w.edit_spies(A, |spies| spies[0].as_mut().unwrap().rank = rank);
        let mut sim = Simulator::from_snapshot(s);
        sim.execute(A, operate(Mission::ListeningPost)).unwrap();
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.diplomatic_visibility(B), Some(levels));
        assert_eq!(completion(&sim), 16);
        let score = |id, opp, attacking| {
            evaluate_unit_strength(
                rules,
                sim.state(),
                sim.runtime(),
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
            i32::from(rules.unit(ids.warrior).melee) + strength
        );
        assert_eq!(
            score(enemy, unit, false),
            i32::from(rules.unit(ids.warrior).melee)
        );
        let (after, _) = advance(sim.snapshot(), 16);
        assert_eq!(after.state().rng(), sim.state().rng());
        let p = after.state().players().get(A).unwrap();
        assert_eq!(p.espionage.spies[0].unwrap().choices.count(), 0);
        assert_eq!(
            PlayerView::from_simulator(&after, A)
                .unwrap()
                .diplomatic_visibility(B),
            Some(levels - if rank >= 2 { 2 } else { 1 })
        );
    }
}

#[test]
fn flying_squadron_castles_grant_and_intelligence_agency_use_distinct_capacity_sources() {
    let (rules, ids) = stock_rules();
    let (sim, home) = scenario(&[PlayerKind::Major; 2], |w| {
        w.player_mut(A).unwrap().leader = Some(c6_rules::Leader::Catherine);
        let home = found(w, A, 2);
        found(w, B, 16);
        home
    });
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let capacity =
        |w: &WorldMut| espionage::capacity(rules, w.state(), w.state().players().get(A).unwrap());
    assert_eq!(capacity(&w), 0);
    w.player_mut(A).unwrap().current_tech = Some(ids.castles);
    assert_eq!(
        c6_sim::progression::credit_science(rules, &mut w, A, 200000),
        Some(ids.castles)
    );
    assert_eq!(capacity(&w), 1);
    let agency = rules
        .buildings
        .iter()
        .find(|b| b.key == "gov_spies")
        .unwrap()
        .kind;
    economy::complete_item(
        rules,
        &mut w,
        sim.runtime(),
        home,
        ProductionItem::Building(agency),
    );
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
    economy::complete_item(
        rules,
        &mut w,
        sim.runtime(),
        home,
        ProductionItem::RepairBuilding(agency),
    );
    assert_eq!(capacity(&w), 2);
    assert_eq!(w.state().players().get(A).unwrap().espionage.spies.len(), 2);
}

fn dam_mission(established: bool) -> (Simulator, CityId) {
    use c6_core::Direction;
    use c6_rules::{DistrictRole, Feature, GovernorPromotion};
    let (rules, ids) = stock_rules();
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (sim, _) = advance(sim.snapshot(), 8);
    let home = sim.state().players().get(A).unwrap().capital;
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for (x, river, owner) in [(3, 2, home), (1, 3, home), (15, 1, city), (17, 1, city)] {
        w.claim_plot_for_city(owner, plot(x));
        w.set_feature(plot(x), Feature::Floodplains);
        w.set_river(plot(x), Direction::East);
        w.set_river(plot(x), Direction::NorthEast);
        w.set_floodplain(plot(x), river, 0x3f);
        if owner == home {
            w.set_improvement(plot(x), ids.farm);
        }
    }
    w.set_river(plot(17), Direction::West);
    w.add_floodplain_edge(plot(17), 2, Direction::West.bit());
    let kind = rules
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Dam)
        .unwrap()
        .kind;
    economy::complete_item(
        rules,
        &mut w,
        sim.runtime(),
        city,
        ProductionItem::District {
            kind,
            plot: plot(17),
        },
    );
    {
        let promo = GovernorPromotion::ReinforcedMaterials;
        let g = promo.governor();
        let mut p = w.player_mut(B).unwrap();
        p.governors.earned[g as usize] = 1 | promo.bit();
        p.governor_assignments[g as usize] = city;
        p.governors
            .sites
            .push((g, city, g.turns_to_establish() - u8::from(!established)));
    }
    *w.gameplay_rng() = roll_seed(196..216);
    let (mut sim, _) = advance(state, 8);
    sim.execute(A, operate(Mission::BreachDam)).unwrap();
    (sim, city)
}

#[test]
fn dam_breach_hits_both_rivers_and_protects_established_liang_only_from_flood() {
    let ids = stock_rules().1;
    for established in [false, true] {
        let (sim, city) = dam_mission(established);
        assert_eq!(completion(&sim), 16);
        let (sim, events) = advance(sim.snapshot(), 16);
        assert!(matches!(
            events.as_slice(),
            [GameEvent::SpyMissionResolved {
                outcome: Outcome::Success,
                ..
            }]
        ));
        let state = sim.state();
        let board = state.board();
        let damaged = |x| {
            state
                .districts()
                .get(board.district(plot(x)).unwrap())
                .unwrap()
                .pillaged
        };
        assert!(damaged(17));
        assert_eq!(damaged(15), !established);
        for kind in [ids.factory, ids.workshop] {
            assert_eq!(
                state
                    .cities()
                    .get(city)
                    .unwrap()
                    .has_operating_building(kind),
                established
            );
        }
        assert!(board.is_improvement_pillaged(plot(3)));
        assert!(!board.is_improvement_pillaged(plot(1)));
        assert_eq!(board.floodplain(plot(17)).unwrap().edges.count_ones(), 2);
    }
}

#[test]
fn contaminated_or_pillaged_dam_aborts_before_the_roll() {
    let (sim, _) = dam_mission(false);
    for fallout in [false, true] {
        let mut state = sim.snapshot();
        let id = state.board().district(plot(17)).unwrap();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        if fallout {
            w.set_fallout(plot(17), 5);
        } else {
            w.edit_district(id, |d| d.pillaged = true);
        }
        let (mut after, events) = advance(state, 9);
        assert!(matches!(
            events.as_slice(),
            [GameEvent::SpyMissionResolved {
                outcome: Outcome::Aborted,
                ..
            }]
        ));
        assert_eq!(after.state().rng(), sim.state().rng());
        assert!(after.execute(A, operate(Mission::BreachDam)).is_err());
    }
}

#[test]
fn fallout_on_a_second_dam_invalidates_the_first_target() {
    let (sim, city) = dam_mission(false);
    let mut state = sim.snapshot();
    let kind = state
        .districts()
        .get(state.board().district(plot(17)).unwrap())
        .unwrap()
        .kind;
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.claim_plot_for_city(city, plot(18));
    economy::complete_item(
        sim.rules(),
        &mut w,
        sim.runtime(),
        city,
        ProductionItem::District {
            kind,
            plot: plot(18),
        },
    );
    w.set_fallout(plot(18), 5);
    let (_, events) = advance(state, 9);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Aborted,
            ..
        }]
    ));
}

#[test]
fn tech_theft_prefers_critical_then_last_in_definition_order_even_without_completed_research() {
    let (rules, ids) = stock_rules();
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (sim, _) = advance(sim.snapshot(), 8);
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    economy::complete_item(
        rules,
        &mut w,
        sim.runtime(),
        city,
        ProductionItem::District {
            kind: ids.campus,
            plot: plot(17),
        },
    );
    let tech = |key: &str| rules.techs.iter().find(|t| t.key == key).unwrap().kind;
    w.player_mut(B)
        .unwrap()
        .techs
        .insert(tech("future_tech").index());
    let mut empty = Simulator::from_snapshot(state.clone());
    assert!(empty.execute(A, operate(Mission::StealTechBoost)).is_err());
    let normal = tech("robotics");
    for (available, expected) in [
        ([ids.writing, ids.archery], ids.writing),
        ([ids.rocketry, normal], ids.rocketry),
        ([ids.rocketry, tech("advanced_ai")], tech("advanced_ai")),
    ] {
        let mut prepared = state.clone();
        let mut w = prepared.world_mut(&mut log);
        w.player_mut(B)
            .unwrap()
            .tech_boosts
            .insert(expected.index());
        for k in available {
            if k != expected {
                w.player_mut(B).unwrap().techs.insert(k.index());
            }
        }
        *w.gameplay_rng() = roll_seed(196..216);
        let mut sim = Simulator::from_snapshot(prepared);
        sim.execute(A, operate(Mission::StealTechBoost)).unwrap();
        let mut lost = sim.snapshot();
        for t in available {
            lost.world_mut(&mut log)
                .player_mut(A)
                .unwrap()
                .techs
                .insert(t.index());
        }
        let (after, events) = advance(lost, 9);
        assert!(matches!(
            events.as_slice(),
            [GameEvent::SpyMissionResolved {
                outcome: Outcome::Aborted,
                ..
            }]
        ));
        assert_eq!(after.state().rng(), sim.state().rng());
        let (after, _) = advance(sim.snapshot(), 16);
        let boosts = &after.state().players().get(A).unwrap().tech_boosts;
        for t in available {
            assert_eq!(boosts.contains(t.index()), t == expected);
        }
    }
}
