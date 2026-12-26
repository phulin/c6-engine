use super::*;
use c6_rules::GreatPersonClass;
use c6_sim::progression::{
    culture::player_tourism_per_turn,
    great_people::settle_great_people,
    works::{self, Order},
};
use c6_state::works::Slot;

#[test]
fn recruited_writer_creates_and_transfers_only_to_compatible_slots() {
    let (r, ids) = stock_rules();
    let (mut sim, (city, venue)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let venue = found(w, A, 9);
        found(w, B, 18);
        w.add_city_building(city, ids.amphitheater);
        w.add_city_building(venue, ids.amphitheater);
        w.player_mut(A).unwrap().gp_points[GreatPersonClass::Writer as usize] = 5900;
        settle_great_people(r, ids, w, A);
        (city, venue)
    });
    let creator = sim.state().players().get(A).unwrap().units[0];
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let from = Slot {
        city,
        building: ids.palace,
        index: 0,
    };
    assert_eq!(
        v.iter_creation_slots(creator).collect::<Vec<_>>(),
        vec![from]
    );
    let to = Slot {
        city: venue,
        building: ids.amphitheater,
        index: 1,
    };
    let tourism = player_tourism_per_turn(r, sim.state(), A);
    sim.execute(
        A,
        Command::GreatWork(Order::Create {
            creator,
            slot: from,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(creator).unwrap().charges, 1);
    assert_eq!(player_tourism_per_turn(r, sim.state(), A), tourism + 2);
    let order = Command::GreatWork(Order::Move { from, to });
    assert!(sim.execute(A, order.clone()).is_err());
    let mut state = sim.snapshot();
    state.world_mut(&mut DeltaLog::new()).set_turn(11);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, order).unwrap();
    assert_eq!(works::output(sim.state().cities().get(city).unwrap()).1, 0);
    assert_eq!(
        works::output(sim.state().cities().get(venue).unwrap())
            .0
            .culture,
        200
    );
    let mut state = sim.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .pillage_building(venue, ids.amphitheater);
    assert_eq!(player_tourism_per_turn(r, &state, A), tourism);
}

#[test]
fn legacy_person_points_extend_with_initial_thresholds() {
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        (found(w, A, 3), found(w, B, 16))
    });
    let mut old = serde_json::to_value(sim.state()).unwrap();
    old["gp_thresholds"].as_array_mut().unwrap().truncate(5);
    let restored: GameState = serde_json::from_value(old).unwrap();
    assert_eq!(restored.gp_thresholds(), [6000; 9]);
}
