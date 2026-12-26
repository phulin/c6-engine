use super::*;
use c6_rules::GreatPersonClass;
use c6_sim::progression::{
    culture::player_tourism_per_turn,
    great_people::settle_great_people,
    works::{self, Order},
};
use c6_sim::{CultureOrder, UnitOrder};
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
        w.change_person_points(A, GreatPersonClass::Writer, 5900);
        settle_great_people(r, ids, w, A);
        (city, venue)
    });
    let creator = sim.state().players().get(A).unwrap().units[0];
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let from = Slot {
        city,
        venue: c6_state::works::Venue::Building(ids.palace),
        index: 0,
    };
    assert_eq!(
        v.iter_creation_slots(creator).collect::<Vec<_>>(),
        vec![from]
    );
    let to = Slot {
        city: venue,
        venue: c6_state::works::Venue::Building(ids.amphitheater),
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
    // Only visual art has a post-creation lock.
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
    assert_eq!(player_tourism_per_turn(r, &state, A), tourism + 2);
}

#[test]
fn legacy_person_points_extend_with_zeroes_and_the_timeline_round_trips() {
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        (found(w, A, 3), found(w, B, 16))
    });
    let mut old = serde_json::to_value(sim.state()).unwrap();
    old["players"]["slots"][0]["gp_points"]
        .as_array_mut()
        .unwrap()
        .truncate(5);
    let restored: GameState = serde_json::from_value(old).unwrap();
    assert_eq!(restored.players().get(A).unwrap().gp_points, [0; 9]);
    assert_eq!(restored.great_people(), sim.state().great_people());
}

#[test]
fn parks_require_a_single_owner_and_protect_the_diamond() {
    use c6_sim::progression::parks;
    let (r, ids) = stock_rules();
    let north = plot(7);
    let (mut sim, (home, nearby, naturalist, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 5);
        let nearby = found(w, A, 12);
        found(w, B, 21);
        for p in parks::site(w.state(), north).unwrap() {
            w.claim_plot_for_city(home, p);
            w.set_feature(p, c6_rules::Feature::Woods);
        }
        (
            home,
            nearby,
            spawn(w, A, ids.naturalist, 7),
            spawn(w, A, ids.builder, 7),
        )
    });
    let base = player_tourism_per_turn(r, sim.state(), A);
    let order = Command::Culture(CultureOrder::CreatePark { naturalist, north });
    let mut invalid = sim.snapshot();
    invalid
        .world_mut(&mut DeltaLog::new())
        .claim_plot_for_city(nearby, north);
    assert!(
        Simulator::from_snapshot(invalid)
            .execute(A, order.clone())
            .is_err()
    );
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_park_sites(naturalist)
            .any(|p| p == north)
    );
    sim.execute(A, order).unwrap();
    assert!(sim.state().units().get(naturalist).is_none());
    assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, 4);
    assert_eq!(parks::amenities(sim.state(), home), 2);
    assert_eq!(parks::amenities(sim.state(), nearby), 1);
    assert_eq!(player_tourism_per_turn(r, sim.state(), A), base + 10);
    assert!(
        sim.execute(
            A,
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: ids.farm
            })
        )
        .is_err()
    );
}

#[test]
fn destroying_the_first_park_does_not_reset_the_world_first_after_reload() {
    use c6_sim::progression::parks;
    let ids = stock_rules().1;
    let (mut sim, (first, [a, b])) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 4);
        let second = found(w, A, 13);
        found(w, B, 21);
        let units = [(home, 6), (second, 15)].map(|(city, x)| {
            for p in parks::site(w.state(), plot(x)).unwrap() {
                w.claim_plot_for_city(city, p);
                w.set_feature(p, c6_rules::Feature::Woods);
            }
            spawn(w, A, ids.naturalist, x)
        });
        (home, units)
    });
    sim.execute(
        A,
        Command::Culture(CultureOrder::CreatePark {
            naturalist: a,
            north: plot(6),
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .remove_city(first)
        .unwrap();
    assert!(state.parks().is_empty());
    let state = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(
        A,
        Command::Culture(CultureOrder::CreatePark {
            naturalist: b,
            north: plot(15),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, 7);
}
#[path = "culture/venues.rs"]
mod venues;
