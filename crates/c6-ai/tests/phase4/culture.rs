use super::*;
use c6_core::{BuildingKind, UnitKind};
use c6_rules::GreatPersonClass;
use c6_sim::progression::{
    culture::player_tourism_per_turn,
    great_people::settle_great_people,
    works::{self, Order},
};
use c6_sim::state::works::Slot;
use c6_sim::{CultureOrder, UnitOrder};

#[test]
fn recruited_writer_creates_and_transfers_only_to_compatible_slots() {
    let r = stock_rules();
    let (mut sim, (city, venue)) = scenario(&[PlayerKind::Major; 2], |w| {
        c6_sim::progression::great_people::initialize(w);
        let city = found(w, A, 3);
        let venue = found(w, A, 9);
        found(w, B, 18);
        w.add_city_building(city, BuildingKind::Amphitheater);
        w.add_city_building(venue, BuildingKind::Amphitheater);
        w.change_person_points(A, GreatPersonClass::Writer, 5900);
        settle_great_people(w, A);
        (city, venue)
    });
    let creator = sim.state().players().get(A).unwrap().units[0];
    let author = sim.state().great_people().individual(creator).unwrap();
    assert_eq!(author.definition().unwrap().key, "valmiki");
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let from = Slot {
        city,
        venue: c6_sim::state::works::Venue::Building(BuildingKind::Palace),
        index: 0,
    };
    assert_eq!(
        v.iter_creation_slots(creator).collect::<Vec<_>>(),
        vec![from]
    );
    let to = Slot {
        city: venue,
        venue: c6_sim::state::works::Venue::Building(BuildingKind::Amphitheater),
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
    assert_eq!(sim.state().units().get(creator).unwrap().charges, 0);
    assert_eq!(
        sim.state()
            .great_people()
            .individual(creator)
            .into_iter()
            .flat_map(|id| c6_sim::progression::works::remaining_works(sim.state(), id))
            .count(),
        1
    );
    assert_eq!(player_tourism_per_turn(r, sim.state(), A), tourism + 4);
    let order = Command::GreatWork(Order::Move { from, to });
    // Only visual art has a post-creation lock.
    sim.execute(A, order).unwrap();
    assert_eq!(works::output(sim.state().cities().get(city).unwrap()).1, 0);
    assert_eq!(
        works::output(sim.state().cities().get(venue).unwrap())
            .0
            .culture,
        400
    );
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .pillage_building(venue, BuildingKind::Amphitheater);
    assert_eq!(player_tourism_per_turn(r, &state, A), tourism + 4);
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
    let r = stock_rules();
    let north = plot(7);
    let (mut sim, (home, nearby, naturalist, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 5);
        let nearby = found(w, A, 12);
        found(w, B, 21);
        w.intelligence_mut().record(
            B,
            A,
            c6_sim::state::intelligence::Contact {
                since: 1,
                level: 0,
                source: None,
                citizen: None,
            },
        );
        for p in parks::site(w.state(), north).unwrap() {
            w.claim_plot_for_city(home, p);
            w.set_feature(p, c6_rules::Feature::Woods);
        }
        (
            home,
            nearby,
            spawn(w, A, UnitKind::Naturalist, 7),
            spawn(w, A, UnitKind::Builder, 7),
        )
    });
    let base = player_tourism_per_turn(r, sim.state(), A);
    let order = Command::Culture(CultureOrder::CreatePark { naturalist, north });
    let mut invalid = sim.snapshot();
    invalid
        .world_mut(&mut c6_sim::SimRuntime::setup())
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
    let south = parks::site(sim.state(), north).unwrap()[3];
    use c6_sim::state::intelligence::{Gossip, Occurrence};
    assert!(sim.state().intelligence().occurrences().iter().any(|o| {
        matches!(o, Occurrence::Incident(i) if i.kind == Gossip::Park && i.plot == Some(south))
    }));
    assert_eq!(parks::amenities(sim.state(), home), 2);
    assert_eq!(parks::amenities(sim.state(), nearby), 1);
    // CreatePark changes the next award. Current grants wait for activation.
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    for city in [home, nearby] {
        let live = view
            .own_city(city)
            .map(|_| c6_sim::economy::city_amenities(sim.rules(), sim.state(), city))
            .unwrap();
        assert_eq!(live.parks, 0);
        assert_eq!(view.city_net_amenities(city), Some(live.net()));
        assert!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .own_city(city)
                .map(|_| c6_sim::economy::city_amenities(sim.rules(), sim.state(), city))
                .is_none()
        );
    }
    assert_eq!(player_tourism_per_turn(r, sim.state(), A), base + 10);
    assert!(
        sim.execute(
            A,
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: c6_core::ImprovementKind::Farm
            })
        )
        .is_err()
    );
}

#[test]
fn destroying_the_first_park_does_not_reset_the_world_first_after_reload() {
    use c6_sim::progression::parks;
    let (mut sim, (first, [a, b])) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 4);
        let second = found(w, A, 13);
        found(w, B, 21);
        let units = [(home, 6), (second, 15)].map(|(city, x)| {
            for p in parks::site(w.state(), plot(x)).unwrap() {
                w.claim_plot_for_city(city, p);
                w.set_feature(p, c6_rules::Feature::Woods);
            }
            spawn(w, A, UnitKind::Naturalist, x)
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
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .remove_city(first)
        .unwrap();
    assert!(state.parks().is_empty());
    let state = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    let mut sim = Simulator::from_snapshot(state);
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

#[test]
fn mountie_spends_both_park_charges_and_stays_in_service() {
    use c6_sim::progression::parks;
    let r = stock_rules();
    let kind = r
        .units
        .iter()
        .find(|d| d.key == "canada_mountie")
        .unwrap()
        .kind;
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 5);
        found(w, B, 19);
        for x in [3, 7] {
            for p in parks::site(w.state(), plot(x)).unwrap() {
                w.claim_plot_for_city(home, p);
                w.set_feature(p, c6_rules::Feature::Woods);
            }
        }
        spawn(w, A, kind, 3)
    });
    for (x, left) in [(3, 1), (7, 0)] {
        if x == 7 {
            let mut s = sim.snapshot();
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
            w.move_unit(unit, plot(7));
            w.edit_unit(unit, |u| {
                u.movement = u.movement_start;
                u.acted_this_turn = false;
            });
            sim = Simulator::from_snapshot(s);
        }
        let north = plot(x);
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .iter_park_sites(unit)
                .any(|p| p == north)
        );
        sim.execute(
            A,
            Command::Culture(CultureOrder::CreatePark {
                naturalist: unit,
                north,
            }),
        )
        .unwrap();
        let u = sim.state().units().get(unit).unwrap();
        assert_eq!(u.charges, left);
        assert!(u.movement.is_zero() && u.acted_this_turn);
    }
    assert_eq!(sim.state().parks().len(), 2);
}
