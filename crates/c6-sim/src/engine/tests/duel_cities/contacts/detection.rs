use super::*;
use c6_core::UnitId;
use c6_state::espionage::{Assignment, Mission, Spy, Station};

fn exposed(sim: &Simulator, id: UnitId) -> bool {
    let s = sim.state();
    visibility::sees_unit(
        sim.rules(),
        s,
        s.players().get(ROME).unwrap(),
        s.units().get(id).unwrap(),
    )
}

fn oracle(sim: &Simulator) {
    sim.runtime.verify_matches_rebuild(sim.state()).unwrap();
    let mut s = sim.snapshot();
    let mut rt = SimRuntime::rebuild(&s);
    visibility::refresh_all(sim.rules(), &mut s.world_mut(&mut DeltaLog::new()), &mut rt);
    for (id, p) in sim.state.players().iter() {
        let expected = s.players().get(id).unwrap();
        assert_eq!(expected.detection, p.detection);
        assert_eq!(expected.visible, p.visible);
    }
}

#[test]
fn stationary_donor_changes_detection_without_revealing_a_second_tile() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let target = shift(at, 2);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_met(ROME, BOLOGNA);
    w.add_envoys(ROME, BOLOGNA, 3);
    w.set_war(ROME, CHINA, true);
    let shooter = spawn_unit(r, &mut w, ROME, ids.archer, at, None);
    let g = w.state().board().geometry();
    let flank = g
        .neighbors_raw(at)
        .into_iter()
        .find(|&p| p.is_some() && g.distance(p, target) == 2)
        .unwrap();
    let donor = spawn_unit(r, &mut w, BOLOGNA, ids.warrior, flank, None);
    let guard = spawn_unit(r, &mut w, CHINA, ids.scout, target, None);
    let camo = r
        .promotions
        .iter()
        .find(|p| p.key == "camouflage")
        .unwrap()
        .kind;
    w.edit_unit(guard, |u| {
        u.promotions.insert(camo.index());
    });
    publish(&mut sim);
    let initial = sim.state.players().get(ROME).unwrap().visible.clone();
    assert!(initial.contains(target.index()) && !exposed(&sim, guard));
    let mut cold = replay(&sim);
    for detector in [true, false, true] {
        for game in [&mut sim, &mut cold] {
            game.state
                .world_mut(&mut game.deltas)
                .edit_unit(donor, |u| {
                    u.kind = if detector { ids.scout } else { ids.warrior }
                });
            publish(game);
            oracle(game);
            assert_eq!(game.state.players().get(ROME).unwrap().visible, initial);
            assert_eq!(exposed(game, guard), detector);
            assert_eq!(
                combat::prepare_unit_attack(
                    r,
                    &game.state,
                    &game.runtime,
                    ROME,
                    shooter,
                    AttackMode::Ranged,
                    target
                )
                .is_ok(),
                detector
            );
        }
        assert_eq!(sim.state, cold.state);
        cold = replay(&sim);
    }
}

#[test]
fn stationed_spy_detects_the_near_ring_and_travel_withdraws_it() {
    let (r, ids) = stock_rules();
    let (mut sim, _) = field();
    let city = capital(&sim.state, CHINA);
    let origin = sim.state.cities().get(city).unwrap().plot;
    let g = sim.state.board().geometry();
    let target = g
        .neighbors_raw(origin)
        .into_iter()
        .find(|&p| {
            p.is_some()
                && !sim
                    .state
                    .players()
                    .get(ROME)
                    .unwrap()
                    .visible
                    .contains(p.index())
                && sim.state.board().landmark(p).is_none()
        })
        .unwrap();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    let guard = spawn_unit(r, &mut w, CHINA, ids.scout, target, None);
    let camo = r
        .promotions
        .iter()
        .find(|p| p.key == "camouflage")
        .unwrap()
        .kind;
    w.edit_unit(guard, |u| {
        u.promotions.insert(camo.index());
    });
    publish(&mut sim);
    for travel in [true, false, true] {
        let mut cold = replay(&sim);
        for game in [&mut sim, &mut cold] {
            game.state
                .world_mut(&mut game.deltas)
                .edit_spies(ROME, |spies| {
                    let assignment = travel.then_some(Assignment {
                        mission: Mission::Travel,
                        completes: 50,
                        siphon: 0,
                    });
                    *spies = vec![Some(Spy {
                        station: Some(Station {
                            city,
                            owner: CHINA,
                            assignment,
                        }),
                        ..Default::default()
                    })];
                });
            publish(game);
            oracle(game);
            assert_eq!(exposed(game, guard), !travel);
        }
        assert_eq!(sim.state, cold.state);
    }
}

#[test]
fn a_replacement_raider_never_inherits_the_previous_shot() {
    let (r, ids) = stock_rules();
    for upgrade in [false, true] {
        let (mut sim, at) = field();
        let target = shift(at, 2);
        let mut w = sim.state.world_mut(&mut sim.deltas);
        w.set_terrain(target, Terrain::Coast, false);
        spawn_unit(r, &mut w, ROME, ids.archer, at, None);
        let ship = spawn_unit(
            r,
            &mut w,
            CHINA,
            r.units.iter().find(|d| d.key == "privateer").unwrap().kind,
            target,
            None,
        );
        w.edit_unit_grants(ship, |grants| grants.concealment_forfeited = true);
        publish(&mut sim);
        assert!(exposed(&sim, ship));
        let mut cold = replay(&sim);
        for game in [&mut sim, &mut cold] {
            let mut w = game.state.world_mut(&mut game.deltas);
            let next = if upgrade {
                economy::actions::apply_upgrade(
                    r,
                    &mut w,
                    CHINA,
                    economy::actions::UpgradePlan {
                        unit: ship,
                        next_kind: r.units.iter().find(|d| d.key == "submarine").unwrap().kind,
                        gold_cost_hundredths: 0,
                        resource: None,
                    },
                )
            } else {
                w.transfer_unit(ship, BOLOGNA);
                ship
            };
            publish(game);
            assert!(!exposed(game, next));
            oracle(game);
        }
        assert_eq!(sim.state, cold.state);
    }
}

#[test]
fn stationary_spy_waits_for_reassignment_to_survey_an_open_ray() {
    let (mut sim, _) = field();
    let city = capital(sim.state(), CHINA);
    let origin = sim.state.cities().get(city).unwrap().plot;
    let b = sim.state.board();
    let g = b.geometry();
    let [blocker, target] = c6_core::Direction::ALL
        .into_iter()
        .find_map(|dir| {
            let a = g.neighbor(origin, dir)?;
            let b2 = g.neighbor(a, dir)?;
            (b.landmark(a).is_none()
                && b.landmark(b2).is_none()
                && !sim
                    .state
                    .players()
                    .get(ROME)
                    .unwrap()
                    .discovered
                    .contains(b2.index()))
            .then_some([a, b2])
        })
        .unwrap();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_terrain(blocker, Terrain::Mountain, false);
    w.set_terrain(target, Terrain::Grassland, false);
    w.set_feature(blocker, Feature::None);
    w.set_feature(target, Feature::None);
    w.edit_spies(ROME, |spies| {
        *spies = vec![Some(Spy {
            station: Some(Station {
                city,
                owner: CHINA,
                assignment: None,
            }),
            ..Default::default()
        })];
    });
    publish(&mut sim);
    assert!(
        !sim.state
            .players()
            .get(ROME)
            .unwrap()
            .discovered
            .contains(target.index())
    );
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        w.set_terrain(blocker, Terrain::Grassland, false);
        publish(game);
        assert!(
            !game
                .state
                .players()
                .get(ROME)
                .unwrap()
                .discovered
                .contains(target.index())
        );
        oracle(game);
        let mut restored = replay(game);
        for game in [game, &mut restored] {
            let mut w = game.state.world_mut(&mut game.deltas);
            w.edit_spies(ROME, |spies| spies[0].as_mut().unwrap().station = None);
            w.edit_spies(ROME, |spies| {
                spies[0].as_mut().unwrap().station = Some(Station {
                    city,
                    owner: CHINA,
                    assignment: None,
                })
            });
            w.set_terrain(blocker, Terrain::Mountain, false);
            w.edit_spies(ROME, |spies| spies[0].as_mut().unwrap().station = None);
            w.set_terrain(target, Terrain::Plains, false);
            assert!(
                visibility::units::placement_discoveries(
                    game.rules(),
                    game.state(),
                    &game.deltas,
                    ROME
                )
                .contains(target.index())
            );
            publish(game);
            oracle(game);
            let p = game.state.players().get(ROME).unwrap();
            assert!(!p.visible.contains(target.index()));
            assert!(p.discovered.contains(target.index()));
            assert_eq!(p.remembered[target.index()].terrain, Terrain::Grassland);
        }
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn detached_detectors_stack_and_follow_direct_patronage_without_granting_sight() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let target = shift(at, 2);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_met(ROME, BOLOGNA);
    w.set_met(CHINA, BOLOGNA);
    w.add_envoys(ROME, BOLOGNA, 3);
    let guard = super::transitions::camouflaged(&mut w, target);
    let scout = spawn_unit(r, &mut w, BOLOGNA, ids.scout, at, None);
    publish(&mut sim);
    assert!(exposed(&sim, guard));
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        // Closing the ray does not replace the detector's stored sight.
        w.set_feature(shift(at, 1), Feature::Woods);
        publish(game);
        let mut w = game.state.world_mut(&mut game.deltas);
        crate::lifecycle::delete_unit(r, &mut w, scout);
        publish(game);
        assert!(!exposed(game, guard));
        let paths = &game.runtime.sight_paths[ROME.index()];
        assert_eq!(paths[at.index()].detected, 0);
        assert_eq!(paths[target.index()].detected, 1);
        assert_eq!(paths[target.index()].visible, 0);
        let mut w = game.state.world_mut(&mut game.deltas);
        w.set_feature(shift(at, 1), Feature::None);
        let second = spawn_unit(r, &mut w, BOLOGNA, ids.scout, at, None);
        w.delay_unit_death(second);
        spawn_unit(r, &mut w, ROME, ids.archer, at, None);
        publish(game);
        assert!(exposed(game, guard));
        assert_eq!(
            game.runtime.sight_paths[ROME.index()][target.index()].detected,
            2
        );
        oracle(game);
    }
    assert_eq!(sim.state, cold.state);
    cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        for (viewer, amount, active) in [(CHINA, 3, false), (ROME, 1, true)] {
            diplomacy::influence::grant(
                r,
                &mut game.state.world_mut(&mut game.deltas),
                viewer,
                BOLOGNA,
                amount,
            );
            publish(game);
            assert_eq!(exposed(game, guard), active);
            let path = game.runtime.sight_paths[ROME.index()][target.index()];
            assert_eq!(
                (path.visible, path.detected),
                (1, if active { 2 } else { 0 })
            );
            oracle(game);
        }
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn war_suspends_emergency_sight_until_the_last_directional_blocker_is_removed() {
    let (r, i) = stock_rules();
    let (mut sim, at) = field();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_emergency_access(ROME, CHINA, true);
    let scout = spawn_unit(r, &mut w, CHINA, i.scout, at, None);
    publish(&mut sim);
    let sees = |game: &Simulator, plot: PlotId| {
        game.state
            .players()
            .get(ROME)
            .unwrap()
            .visible
            .contains(plot.index())
    };
    assert!(sees(&sim, at));
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_war(ROME, CHINA, true);
    let next = shift(at, 4);
    w.move_unit(scout, next);
    publish(&mut sim);
    assert!(!sees(&sim, at));
    assert!(!sees(&sim, next));
    let detects = |g: &Simulator, site: PlotId| {
        g.state
            .players()
            .get(ROME)
            .unwrap()
            .detection
            .contains(site.index())
    };
    assert!(detects(&sim, at));
    assert!(!detects(&sim, next));
    oracle(&sim);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        w.end_war(CHINA, ROME, true);
        // Opposite caller removed only one of China's two suspensions.
        w.set_emergency_access(ROME, CHINA, false);
        w.set_emergency_access(ROME, CHINA, true);
        publish(game);
        assert!(!sees(game, next));
        oracle(game);
        game.state
            .world_mut(&mut game.deltas)
            .end_war(ROME, CHINA, true);
        publish(game);
        assert!(sees(game, next));
        assert!(detects(game, at));
        assert!(!detects(game, next));
        oracle(game);
        // Removing a missing count saturates. A fresh placement then
        // contributes normally, including after a cold runtime rebuild.
        game.state.world_mut(&mut game.deltas).move_unit(scout, at);
        publish(game);
        assert_eq!(
            game.runtime.sight_paths[ROME.index()][at.index()].detected,
            2
        );
        game.state
            .world_mut(&mut game.deltas)
            .move_unit(scout, next);
        publish(game);
        assert_eq!(
            game.runtime.sight_paths[ROME.index()][at.index()].detected,
            1
        );
        assert!(detects(game, next));
        oracle(game);
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn detached_outer_ring_is_frozen_even_when_destruction_and_suspension_share_a_batch() {
    let (r, i) = stock_rules();
    let (mut sim, at) = field();
    let far = shift(at, 2);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_emergency_access(ROME, CHINA, true);
    let scout = spawn_unit(r, &mut w, CHINA, i.scout, at, None);
    publish(&mut sim);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        crate::lifecycle::delete_unit(r, &mut w, scout);
        w.set_war(ROME, CHINA, true);
        publish(game);
        let paths = &game.runtime.sight_paths[ROME.index()];
        assert_eq!(paths[at.index()].detected, 0);
        assert_eq!(
            (paths[far.index()].visible, paths[far.index()].detected),
            (0, 1)
        );
        oracle(game);
        let mut w = game.state.world_mut(&mut game.deltas);
        w.end_war(ROME, CHINA, true);
        w.set_emergency_access(ROME, CHINA, false);
        publish(game);
        assert_eq!(
            game.runtime.sight_paths[ROME.index()][far.index()].detected,
            0
        );
        oracle(game);
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn defeated_donor_cannot_leave_a_deficit_against_future_placements() {
    let (r, i) = stock_rules();
    let (mut sim, at) = field();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_war(ROME, CHINA, true);
    w.set_emergency_access(ROME, CHINA, true);
    let unit = spawn_unit(r, &mut w, CHINA, i.warrior, at, None);
    publish(&mut sim);
    sim.state
        .world_mut(&mut sim.deltas)
        .end_war(ROME, CHINA, true);
    publish(&mut sim);
    let layer = |game: &Simulator| game.runtime.sight_paths[ROME.index()][at.index()];
    assert_eq!((layer(&sim).visible, layer(&sim).detected), (1, 0));
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.mark_defeated(CHINA);
    w.delay_unit_death(unit);
    w.reset_wars_on_defeat(CHINA);
    publish(&mut sim);
    assert!(
        sim.state
            .players()
            .get(ROME)
            .unwrap()
            .detection_offsets
            .is_empty()
    );
    spawn_unit(
        r,
        &mut sim.state.world_mut(&mut sim.deltas),
        ROME,
        i.warrior,
        at,
        None,
    );
    publish(&mut sim);
    assert_eq!(layer(&sim).detected, 1);
    oracle(&sim);
}

#[test]
fn inherited_peace_precedes_the_new_patrons_only_sight_grant() {
    use c6_state::{Delta, diplomacy::WarCause::Suzerain};
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_met(ROME, BOLOGNA);
    w.set_met(CHINA, BOLOGNA);
    w.add_envoys(CHINA, BOLOGNA, 4);
    w.set_war(ROME, CHINA, true);
    w.begin_war(BOLOGNA, ROME, Suzerain(CHINA));
    spawn_unit(r, &mut w, BOLOGNA, ids.scout, at, None);
    let departing = spawn_unit(r, &mut w, ROME, ids.warrior, shift(at, 4), None);
    publish(&mut sim);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        diplomacy::influence::grant(r, &mut w, ROME, BOLOGNA, 5);
        crate::lifecycle::delete_unit(r, &mut w, departing);
        let links: Vec<_> = w
            .pending_changes()
            .pending_sight()
            .iter()
            .filter_map(|step| match *step {
                Delta::SharedSightChanged {
                    donor: BOLOGNA,
                    viewer,
                    added,
                } => Some((viewer, added)),
                Delta::AllianceSightChanged { donor: BOLOGNA, .. } => {
                    panic!("war touched an unregistered sight grant")
                }
                _ => None,
            })
            .collect();
        assert_eq!(links, [(CHINA, false), (ROME, true)]);
        publish(game);
        let target = shift(at, 2);
        for (viewer, expected) in [(ROME, 1), (CHINA, 0)] {
            let path = game.runtime.sight_paths[viewer.index()][target.index()];
            assert_eq!((path.visible, path.detected), (expected, expected));
            assert!(
                game.state
                    .players()
                    .get(viewer)
                    .unwrap()
                    .detection_offsets
                    .is_empty()
            );
        }
        oracle(game);
    }
    assert_eq!(sim.state, cold.state);
}
