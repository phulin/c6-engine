use super::*;
use c6_core::{TechKind, UnitKind};
use c6_sim::MovementOrder;
use c6_sim::movement::{NavView, route};

fn naval(key: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}

#[test]
fn a_visible_sea_plot_can_hold_an_undetected_raider() {
    for key in [
        "privateer",
        "submarine",
        "nuclear_submarine",
        "german_uboat",
    ] {
        let (sim, (raider, archer, ship)) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_war(A, B, true);
            for x in 3..=8 {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            (
                spawn(w, B, naval(key), 6),
                spawn(w, A, UnitKind::Archer, 4),
                spawn(w, A, UnitKind::Galley, 3),
            )
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(view.is_visible(plot(6)));
        assert!(!view.iter_visible_foreign_units().any(|u| u.id == raider));
        // The enemy can initiate contact without revealing its own unit.
        assert!(view.has_met(B));
        assert!(view.iter_legal_attacks(archer).next().is_none());
        let mut queries = view.spatial_queries(Default::default());
        assert_eq!(queries.next_turn_danger()[plot(4).index()], 0);
        assert!(queries.route(ship, plot(6)).is_some());
        assert!(
            queries
                .attack_origins(archer, AttackMode::Ranged, plot(6), 1)
                .is_empty()
        );
        let mut rt = SimRuntime::rebuild(sim.state());
        assert!(route(sim.state(), &mut rt, ship, plot(6), NavView::Actual, 80).is_none());
    }
}

#[test]
fn destroyer_reveals_a_submarine_to_other_attackers_then_loses_it() {
    let (mut sim, (ship, archer, sub)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        found(w, B, 21);
        for x in 4..=9 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.set_war(A, B, true);
        let archer = spawn(w, A, UnitKind::Archer, 3);
        let position = w
            .state()
            .board()
            .geometry()
            .in_radius(plot(6), 2)
            .find(|&(p, d)| d == 2 && !w.state().board().terrain(p).is_water())
            .unwrap()
            .0;
        w.move_unit(archer, position);
        (
            spawn(w, A, naval("destroyer"), 4),
            archer,
            spawn(w, B, naval("submarine"), 6),
        )
    });
    let sees = |sim: &Simulator| {
        PlayerView::from_simulator(sim, A)
            .unwrap()
            .iter_visible_foreign_units()
            .any(|u| u.id == sub)
    };
    assert!(sees(&sim));
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: ship,
            to: plot(5),
        }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: ship,
            to: plot(4),
        }),
    )
    .unwrap();
    assert!(sees(&sim));
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_legal_attacks(archer)
            .collect::<Vec<_>>()
            .iter()
            .any(|a| a.target_plot == plot(6))
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);

    w.remove_unit(ship);
    c6_sim::visibility::refresh_all(&mut w);
    let sim = Simulator::from_snapshot(state);
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(6))
    );
    assert!(!sees(&sim));
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_legal_attacks(archer)
            .collect::<Vec<_>>()
            .is_empty()
    );
}

#[test]
fn camouflage_is_revealed_on_approach_and_stops_a_persistent_order() {
    let r = stock_rules();
    let camo = r
        .promotions
        .iter()
        .find(|p| p.key == "camouflage")
        .unwrap()
        .kind;
    let (mut sim, (unit, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        found(w, B, 18);
        w.set_war(A, B, true);
        let scout = spawn(w, B, UnitKind::Scout, 6);
        w.grant_unit_promotion(scout, camo.index());
        (spawn(w, A, UnitKind::Horseman, 4), scout)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.is_visible(plot(6)));
    assert!(v.iter_visible_foreign_units().next().is_none());
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveTo {
            unit,
            destination: plot(8),
        }),
    )
    .unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.plot, plot(5));
    assert_eq!(u.orders, UnitOrders::IDLE);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.iter_visible_foreign_units().any(|u| u.id == enemy));
    assert!(v.iter_legal_attacks(unit).any(|a| a.target_plot == plot(6)));
}

#[test]
fn suzerain_receives_direct_city_state_sight_and_loses_it_on_an_envoy_tie() {
    let (sim, _) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 1);
            found(w, B, 22);
            found(w, C, 13);
            w.add_envoys(A, C, 3);
            spawn(w, C, UnitKind::Warrior, 10);
        },
    );
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(8))
    );
    let mut state = sim.snapshot();
    let mut rt = SimRuntime::rebuild(&state);
    let mut w = state.world_mut(&mut rt);
    w.add_envoys(B, C, 3);
    c6_sim::visibility::refresh_all(&mut w);
    let p = state.players().get(A).unwrap();
    assert!(!p.visible.contains(plot(8).index()));
    assert!(p.discovered.contains(plot(8).index()));
}

#[test]
fn a_spotter_does_not_enable_fire_through_a_mountain() {
    for mountain in [false, true] {
        let (sim, archer) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_war(A, B, true);
            if mountain {
                w.set_terrain(plot(5), Terrain::Mountain, false);
            }
            let archer = spawn(w, B, UnitKind::Archer, 4);
            w.set_unit_movement(archer, MovementPoints::from_whole(1));
            spawn(w, B, UnitKind::Builder, 7);
            spawn(w, A, UnitKind::Builder, 3);
            spawn(w, A, UnitKind::Warrior, 6);
            archer
        });
        let shooter = PlayerView::from_simulator(&sim, B).unwrap();
        assert!(shooter.is_visible(plot(6)));
        assert_eq!(
            shooter
                .iter_legal_attacks(archer)
                .collect::<Vec<_>>()
                .iter()
                .any(|a| a.target_plot == plot(6)),
            !mountain
        );
        assert_eq!(
            shooter
                .spatial_queries(Default::default())
                .attack_origins(archer, AttackMode::Ranged, plot(6), 1)
                .is_empty(),
            mountain
        );
        let viewer = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            viewer.spatial_queries(Default::default()).danger()[plot(6).index()],
            u16::from(!mountain)
        );
    }
}

#[test]
fn melee_danger_respects_land_and_water_boundaries() {
    let (sim, warrior) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_war(A, B, true);
        w.set_terrain(plot(5), Terrain::Coast, false);
        spawn(w, A, UnitKind::Galley, 5);
        spawn(w, A, UnitKind::Builder, 3);
        spawn(w, B, UnitKind::Warrior, 4)
    });
    let shooter = PlayerView::from_simulator(&sim, B).unwrap();
    assert!(
        !shooter
            .iter_legal_attacks(warrior)
            .collect::<Vec<_>>()
            .iter()
            .any(|a| a.target_plot == plot(5))
    );
    let viewer = PlayerView::from_simulator(&sim, A).unwrap();
    let mut queries = viewer.spatial_queries(Default::default());
    let danger = queries.next_turn_danger();
    assert_eq!(danger[plot(5).index()], 0);
    assert_eq!(danger[plot(3).index()], 1);
}

#[test]
fn walls_and_encampment_have_separate_firing_lines_and_cooldowns() {
    use c6_sim::combat::strikes::{Site, prepare};
    for blocked in [false, true] {
        let (sim, (city, target)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, B, 4);
            w.set_war(A, B, true);
            w.set_city_outer_max_hp(city, 100);
            w.set_city_strikes(city, 1);
            w.set_city_outer_hp(city, 100);
            if blocked {
                w.set_terrain(plot(5), Terrain::Mountain, false);
            }
            w.insert_district(c6_sim::state::District {
                construction_cost: 0,
                suspended_progress: 0,
                suspended_fraction: 0,
                repair_air_slots: 0,
                extra_regional_range: 0,
                extra_regional_production: 0,
                extra_regional_entertainment: 0,
                strikes_remaining: 0,
                last_damage_turn: None,
                id: c6_core::DistrictId::NONE,
                city,
                kind: c6_core::DistrictKind::Encampment,
                plot: plot(8),
                completed: true,
                pillaged: false,
                hp: 100,
                max_hp: 100,
                outer_hp: 100,
                outer_max_hp: 100,
            });
            spawn(w, A, UnitKind::Builder, 3);
            spawn(w, B, UnitKind::Builder, 7);
            (city, spawn(w, A, UnitKind::Warrior, 6))
        });
        assert_eq!(
            prepare(sim.state(), B, Site::City(city), target).is_ok(),
            !blocked
        );
        let viewer = PlayerView::from_simulator(&sim, A).unwrap();
        let mut queries = viewer.spatial_queries(Default::default());
        assert_eq!(queries.danger()[plot(6).index()], u16::from(!blocked));
        assert_eq!(
            queries.take_next_turn_danger()[plot(6).index()],
            1 + u16::from(!blocked)
        );
    }
}

#[test]
fn sentry_ignores_woods_and_rainforest_but_not_hills() {
    let r = stock_rules();
    let sentry = r
        .promotions
        .iter()
        .find(|p| p.key == "sentry")
        .unwrap()
        .kind;
    for feature in [c6_rules::Feature::Woods, c6_rules::Feature::Rainforest] {
        for (promoted, hill) in [(false, false), (true, false), (true, true)] {
            let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
                w.set_terrain(plot(5), Terrain::Grassland, hill);
                w.set_feature(plot(5), feature);
                let scout = spawn(w, A, UnitKind::Scout, 4);
                if promoted {
                    w.grant_unit_promotion(scout, sentry.index());
                }
            });
            let viewer = PlayerView::from_simulator(&sim, A).unwrap();
            assert_eq!(viewer.is_visible(plot(6)), promoted && !hill);
        }
    }
}

#[test]
fn long_range_detection_is_limited_to_the_detectors_domain() {
    let r = stock_rules();
    let camo = r
        .promotions
        .iter()
        .find(|p| p.key == "camouflage")
        .unwrap()
        .kind;
    for sea_source in [false, true] {
        for sea_target in [false, true] {
            let (mut sim, (detector, hidden)) = scenario(&[PlayerKind::Major; 2], |w| {
                found(w, A, 1);
                found(w, B, 19);
                if sea_source {
                    for x in 4..=5 {
                        w.set_terrain(plot(x), Terrain::Coast, false);
                    }
                }
                if sea_target {
                    w.set_terrain(plot(6), Terrain::Coast, false);
                }
                let detector = spawn(
                    w,
                    A,
                    if sea_source {
                        naval("destroyer")
                    } else {
                        UnitKind::Scout
                    },
                    4,
                );
                let hidden = if sea_target {
                    spawn(w, B, naval("submarine"), 6)
                } else {
                    let id = spawn(w, B, UnitKind::Scout, 6);
                    w.grant_unit_promotion(id, camo.index());
                    id
                };
                (detector, hidden)
            });
            let detected = |sim: &Simulator| {
                let view = PlayerView::from_simulator(sim, A).unwrap();
                assert!(view.is_visible(plot(6)));
                view.iter_visible_foreign_units().any(|u| u.id == hidden)
            };
            assert_eq!(detected(&sim), sea_source == sea_target);
            sim.execute(
                A,
                Command::Movement(MovementOrder::MoveUnit {
                    unit: detector,
                    to: plot(5),
                }),
            )
            .unwrap();
            assert!(detected(&sim));
            sim.execute(
                A,
                Command::Movement(MovementOrder::MoveUnit {
                    unit: detector,
                    to: plot(4),
                }),
            )
            .unwrap();
            assert_eq!(detected(&sim), sea_source == sea_target);
        }
    }
}

#[test]
fn contact_eureka_publishes_quest_suzerainty_in_the_same_move() {
    use c6_sim::state::quests::{Assignment, Quest};
    let (mut sim, unit) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 1);
            found(w, B, 14);
            found(w, C, 21);
            spawn(w, C, UnitKind::Warrior, 19);
            spawn(w, B, UnitKind::Warrior, 9);
            w.set_met(A, C);
            w.add_envoys(A, C, 2);
            w.assign_quest(Assignment {
                actor: A,
                minor: C,
                objective: Quest::Eureka(TechKind::Writing),
            });
            spawn(w, A, UnitKind::Warrior, 6)
        },
    );
    assert!(!sim.state().diplomacy().has_met(A, B));
    assert!(
        !sim.state()
            .players()
            .get(A)
            .unwrap()
            .visible
            .contains(plot(19).index())
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(7) }),
    )
    .unwrap();
    assert!(sim.state().diplomacy().has_met(A, B));
    // Contact triggers Writing for both sides. Only the issuer's
    // private notice belongs in the movement report.
    assert!(
        sim.state()
            .players()
            .get(B)
            .unwrap()
            .tech_boosts
            .contains(TechKind::Writing.index())
    );
    assert_eq!(sim.state().suzerain(C), Some(A));
    let p = sim.state().players().get(A).unwrap();
    assert!(p.visible.contains(plot(19).index()));
    assert!(p.detection.contains(plot(19).index()));
}

#[test]
fn withdrawing_a_detector_rechecks_water_on_its_original_footprint() {
    let target = plot(6);
    let detected = |sim: &Simulator| {
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .detection
            .contains(target.index())
    };
    for flooded in [true, false] {
        let (mut sim, (scout, nearby)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 1);
            found(w, B, 19);
            if !flooded {
                w.set_terrain(target, Terrain::Coast, false);
            }
            let scout = spawn(w, A, UnitKind::Scout, 4);
            let nearby = (!flooded).then(|| spawn(w, A, UnitKind::Warrior, 7));
            (scout, nearby)
        });
        assert!(detected(&sim));
        sim.world_mut().set_terrain(
            target,
            if flooded {
                Terrain::Coast
            } else {
                Terrain::Grassland
            },
            false,
        );
        let mut restored = Simulator::from_snapshot(sim.snapshot());
        for game in [&mut sim, &mut restored] {
            game.world_mut().move_unit(scout, plot(2));
            // On flooding the land detector no longer withdraws an outer
            // count. On drainage it spends the nearby warrior's count.
            assert_eq!(detected(game), flooded);
            *game = Simulator::from_snapshot(game.snapshot());
            if let Some(id) = nearby {
                game.world_mut().move_unit(id, plot(11));
                game.world_mut().move_unit(id, plot(7));
                assert!(detected(game));
            }
        }
        assert_eq!(sim.state(), restored.state());
    }
}

#[test]
fn a_concealed_peaceful_submarine_blocks_a_visible_stop_but_not_transit() {
    use c6_sim::movement::search::MovementPolicy;
    let (sim, (ship, sub)) = scenario(&[PlayerKind::Major; 2], |w| {
        for x in 3..=8 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        (
            spawn(w, A, UnitKind::Galley, 4),
            spawn(w, B, naval("nuclear_submarine"), 6),
        )
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.is_visible(plot(6)));
    assert!(!view.iter_visible_foreign_units().any(|u| u.id == sub));
    let mut q = view.spatial_queries(Default::default());
    assert!(q.ordered(ship, plot(6), MovementPolicy::MOVE).is_none());
    assert!(q.ordered(ship, plot(7), MovementPolicy::MOVE).is_some());
}
