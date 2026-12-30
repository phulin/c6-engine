//! Late Duel stages where the parent order, child order and unit IDs disagree.
use super::*;
use c6_core::UnitKind;

pub(super) fn field(w: &mut WorldMut<'_>, city: CityId) -> Base {
    let r = stock_rules();
    let c = w.state().cities().get(city).unwrap();
    let plot = c
        .territory
        .iter()
        .copied()
        .find(|&p| p != c.plot && w.state().board().is_passable_land(p))
        .unwrap();
    let kind = r
        .districts
        .iter()
        .find(|d| d.role == c6_rules::DistrictRole::Aerodrome)
        .unwrap()
        .kind;
    economy::complete_item(w, city, ProductionItem::District { kind, plot });
    Base::Aerodrome(w.state().board().district(plot).unwrap())
}

pub(super) fn deck(w: &mut WorldMut<'_>, near: PlotId) -> Base {
    let b = w.state().board();
    let p = b
        .geometry()
        .in_radius(near, 10)
        .find(|&(p, _)| b.is_navigable_water(p) && b.owner(p).is_none())
        .unwrap()
        .0;
    Base::Carrier(spawn_at(w, B, UnitKind::AircraftCarrier, p))
}

fn activate(sim: &mut Simulator) {
    let mut resumed = checkpoint(sim);
    for game in [&mut *sim, &mut resumed] {
        game.execute(A, Command::ForceEndTurn).unwrap();
        assert_eq!(game.state().active_player(), B);
    }
    assert_eq!(sim.state(), resumed.state());
}

#[test]
fn aircraft_arriving_at_an_occupied_district_join_its_next_evacuation() {
    for resident in [false, true] {
        let (mut game, (first, second, ship, target)) = duel(|w, _, qin| {
            let center = Base::Center(qin);
            let home = center.plot(w.state()).unwrap();
            let id = w.state().board().district(home).unwrap();
            let base = field(w, qin);
            let target = base.plot(w.state()).unwrap();
            let ship = deck(w, home);
            plane(w, B, UnitKind::Bomber, ship);
            let first = plane(w, B, UnitKind::Fighter, center);
            let second = resident.then(|| plane(w, B, UnitKind::Bomber, base));
            w.edit_district(id, |d| d.pillaged = true);
            spawn_at(w, A, UnitKind::Infantry, target);
            (first, second, ship, target)
        });
        activate(&mut game);
        // The disabled center can send a plane to the occupied Aerodrome.
        // The resident gets the final deck slot before this new arrival.
        let survivor = second.unwrap_or(first);
        assert_eq!(game.state().flight(survivor).unwrap().base, ship);
        assert_eq!(game.state().units().get(first).is_some(), !resident);
        assert!(
            !game
                .runtime()
                .units_at(target)
                .any(|u| u == survivor || u == first)
        );
        let p = ship.plot(game.state()).unwrap();
        assert!(game.runtime().units_at(p).any(|u| u == survivor));
    }
}

#[test]
fn district_then_ordered_strip_children_compete_for_the_last_deck_slots() {
    let (mut game, (ship, center, resident, later, other)) = duel(|w, _, qin| {
        let home = Base::Center(qin).plot(w.state()).unwrap();
        let p = strip_site(w.state(), home, 3, 5);
        let q = strip_site(w.state(), home, 6, 7);
        let (a, b) = (p.max(q), p.min(q));
        let early = strip(w, B, a);
        let late = strip(w, B, b);
        let ship = deck(w, home);
        let other = plane(w, B, UnitKind::Fighter, late);
        let later = plane(w, B, UnitKind::Fighter, late);
        let resident = plane(w, B, UnitKind::Fighter, early);
        w.move_unit(later, a);
        w.base_aircraft(later, early);
        let center = plane(w, B, UnitKind::Fighter, Base::Center(qin));
        let id = w.state().board().district(home).unwrap();
        w.edit_district(id, |d| d.pillaged = true);
        w.damage_improvement(a);
        w.damage_improvement(b);
        (ship, center, resident, later, other)
    });
    activate(&mut game);
    let wing: Vec<_> = game
        .state()
        .flights()
        .iter()
        .filter(|f| f.base == ship)
        .map(|f| f.unit)
        .collect();
    assert_eq!(wing, [center, resident]);
    for id in [later, other] {
        assert!(game.state().units().get(id).is_none());
    }
    let Base::Carrier(carrier) = ship else {
        unreachable!()
    };
    let mut resumed = checkpoint(&game);
    for g in [&mut game, &mut resumed] {
        g.execute(B, Command::Unit(UnitOrder::Delete { unit: carrier }))
            .unwrap();
        assert!(g.state().flights().is_empty());
    }
    assert_eq!(game.state(), resumed.state());
}

#[test]
fn full_deck_and_full_center_can_each_use_the_other_receiver_at_the_same_port() {
    for full_deck in [false, true] {
        let (mut sim, (unit, target, expected)) = duel(|w, rome, _| {
            let b = w.state().board();
            let origin = Base::Center(rome).plot(w.state()).unwrap();
            let p = b
                .geometry()
                .in_radius(origin, 13)
                .find(|&(p, d)| {
                    d >= 4
                        && b.is_coastal_land(p)
                        && b.is_passable_land(p)
                        && b.owner(p).is_none()
                        && b.improvement(p).is_none()
                        && b.natural_wonder(p).is_none()
                        && w.state()
                            .cities()
                            .iter()
                            .all(|(_, c)| b.geometry().distance(c.plot, p) >= 4)
                })
                .unwrap()
                .0;
            let settler = spawn_at(w, A, UnitKind::Settler, p);
            let city = lifecycle::apply_found_city(w, A, settler, p, "Port".into());
            let port = Base::Center(city);
            let deck = Base::Carrier(spawn_at(w, A, UnitKind::AircraftCarrier, p));
            let (target, expected) = if full_deck {
                plane(w, A, UnitKind::Bomber, deck);
                (deck, port)
            } else {
                (port, deck)
            };
            plane(w, A, UnitKind::Bomber, target);
            (
                plane(w, A, UnitKind::Fighter, Base::Center(rome)),
                target,
                expected,
            )
        });
        let mut resumed = checkpoint(&sim);
        for g in [&mut sim, &mut resumed] {
            let order = Order::Rebase { unit, base: target };
            assert!(
                c6_sim::combat::air::forecast_order(g.rules(), g.state(), view(g).actor(), order)
                    .is_some()
            );
            g.execute(A, Command::Air(order)).unwrap();
            assert_eq!(
                view(g)
                    .own_unit(unit)
                    .and_then(|_| g.state().flight(unit))
                    .unwrap()
                    .base,
                expected
            );
        }
        assert_eq!(sim.state(), resumed.state());
    }
}
