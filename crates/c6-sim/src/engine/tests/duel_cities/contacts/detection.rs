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
