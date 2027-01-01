use super::*;
use c6_core::UnitKind;

fn pursuit(age: usize, last: u32) -> (Simulator, UnitId, CityId) {
    let (sim, (ship, guard, city)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        w.set_turn(9);
        for x in 8..=11 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let city = found(w, A, 7);
        found(w, B, 22);
        let guard = spawn(w, A, UnitKind::Warrior, last);
        w.place_camp(plot(14), 1);
        let tribe = w
            .start_tribe(
                plot(14),
                TribeName {
                    kind: TribeKind::Naval,
                    number: 1,
                },
            )
            .unwrap();
        let ship = spawn(w, C, UnitKind::Galley, 9);
        w.set_unit_tribe(ship, Some(tribe));
        w.set_tribe_scout(tribe, ship);
        w.set_raid_cooldown(A, 20);
        (ship, guard, city)
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.observe_armies(C, &[guard], false);
    w.move_unit(ship, plot(10));
    w.move_unit(guard, plot(7));
    for _ in 0..age {
        w.observe_armies(C, &[], true);
    }
    (resume(state), ship, city)
}

#[test]
fn naval_explorer_tracks_last_turns_warrior_then_hits_the_city_after_reveal() {
    // XP2 Duel T9. The last turn's sighting was of the Warrior.
    // Only after the Galley approaches does the city defend in its place.
    let (mut sim, ship, city) = pursuit(1, 7 + 24);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.is_discovered(plot(7)) && !v.is_visible(plot(7)));
    assert!(v.visible_target(AttackMode::Melee, plot(7)).is_none());
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveVia {
            unit: ship,
            via: vec![plot(9)],
            destination: plot(8)
        })
    );
    sim.execute(C, cmd).unwrap();
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let strike = choose(&sim, &mut ai);
    assert_eq!(choose(&resume(sim.snapshot()), &mut restored), strike);
    sim.execute(C, strike).unwrap();
    let galley = sim.state().units().get(ship).unwrap();
    assert_eq!(galley.plot, plot(8));
    assert!(galley.hp < 100);
    assert!(sim.state().cities().get(city).unwrap().hp < 200);
}

#[test]
fn naval_contact_requires_exactly_one_tick_and_at_most_two_hexes() {
    for (age, last, expected) in [
        (0, 7 + 24, 0),
        (1, 7 + 24, 1),
        (1, 5, 1),
        (1, 4, 0),
        (2, 7 + 24, 0),
    ] {
        let (sim, ship, _) = pursuit(age, last);
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let mut count = 0;
        v.spatial_queries(Default::default())
            .pursuit_attacks(ship, |c| {
                assert_eq!(
                    (c.plot, c.position.plot, c.position.turn),
                    (plot(7), plot(8), 1)
                );
                count += 1;
            });
        assert_eq!(count, expected, "age {age}, prior x {last}");
    }
}

#[test]
fn naval_explorer_spends_the_last_point_staging_for_a_second_turn_attack() {
    let (sim, ship, city) = pursuit(1, 7 + 24);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .move_unit(ship, plot(11));
    let mut sim = resume(state);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let mut positions = vec![];
    v.spatial_queries(Default::default())
        .pursuit_attacks(ship, |c| positions.push((c.position.plot, c.position.turn)));
    assert_eq!(positions, [(plot(8), 2)]);
    let mut ai = NpcDriver::new();
    let before = sim.state().cities().get(city).unwrap().hp;
    let order = choose(&sim, &mut ai);
    sim.execute(C, order).unwrap();
    let u = sim.state().units().get(ship).unwrap();
    assert_eq!(u.plot, plot(8));
    assert!(u.movement.is_zero());
    assert_eq!(sim.state().cities().get(city).unwrap().hp, before);
}
