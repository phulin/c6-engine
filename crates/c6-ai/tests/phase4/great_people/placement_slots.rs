use super::*;
use c6_state::ProductionOrder;

fn port(w: &mut WorldMut<'_>, owner: PlayerId, x: u32, districts: bool) -> CityId {
    let (r, i) = stock_rules();
    w.set_terrain(plot(x + 1), Terrain::Coast, false);
    let city = found(w, owner, x);
    if districts {
        for (kind, site) in [(i.harbor, x + 1), (i.campus, x - 1)] {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(site),
                },
            );
        }
    }
    city
}

fn leaders(w: &mut WorldMut<'_>) {
    for (id, leader) in [(A, Leader::Trajan), (B, Leader::QinShiHuang)] {
        let mut p = w.player_mut(id).unwrap();
        p.set_leader(Some(leader));
        p.set_human_difficulty(Some(Difficulty::Prince));
        p.set_gold(300000);
    }
}

#[test]
fn conquest_recycles_city_and_district_slots_before_patronage() {
    let (r, i) = stock_rules();
    let (sim, (target, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
        leaders(w);
        found(w, A, 5);
        let lost = port(w, A, 2, true);
        port(w, A, 8, true);
        found(w, B, 21);
        let target = port(w, B, 14, true);
        w.transfer_city(lost, B);
        w.edit_city(target, |c| c.hp = 1);
        w.set_war(A, B, true);
        settle_great_people(r, i, w, A);
        (target, spawn(w, A, i.warrior, 13))
    });
    let mut replay = restore(&sim, A);
    let mut live = sim;
    for s in [&mut live, &mut replay] {
        attack(s, attacker, 14);
        s.execute(
            A,
            Command::City(CityOrder::ResolveCapture {
                city: target,
                disposition: c6_sim::CaptureDisposition::Keep,
            }),
        )
        .unwrap();
        let p = s.state().players().get(A).unwrap();
        assert_eq!(p.cities.last(), Some(&target));
        assert_eq!(p.cities_in_slot_order().nth(1), Some(target));
        for (class, x) in [(G::Admiral, 15), (G::Scientist, 14)] {
            let offer = choice(s, A, class).unwrap();
            perform(s, A, Patronize(offer.person, Gold));
            let id = *s.state().players().get(A).unwrap().units.last().unwrap();
            assert_eq!(s.state().units().get(id).unwrap().plot, plot(x));
            let moment = s
                .state()
                .great_people()
                .recruitment_moments(A)
                .last()
                .unwrap();
            assert_eq!(moment.plot, plot(x));
            assert_eq!(moment.city_name.is_some(), class != G::Admiral);
        }
    }
    assert_eq!(live.state(), replay.state());
}

#[test]
fn last_naval_fallback_and_manual_transfer_use_local_district_order() {
    let (r, i) = stock_rules();
    let (sim, admiral) = scenario(&[PlayerKind::Major; 2], |w| {
        leaders(w);
        found(w, A, 5);
        let lost = port(w, A, 2, false);
        port(w, A, 8, false);
        port(w, A, 14, false);
        found(w, B, 21);
        w.transfer_city(lost, B);
        port(w, A, 18, false);
        settle_great_people(r, i, w, A);
        spawn(w, A, i.great_admiral, 8)
    });
    let mut sim = restore(&sim, A);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.iter_transfer_destinations(admiral).collect::<Vec<_>>(),
        [plot(18), plot(14)]
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::TransferToCity {
            unit: admiral,
            to: plot(18),
        }),
    )
    .unwrap();
    let offer = choice(&sim, A, G::Admiral).unwrap();
    perform(&mut sim, A, Patronize(offer.person, Gold));
    let id = *sim.state().players().get(A).unwrap().units.last().unwrap();
    assert_eq!(sim.state().units().get(id).unwrap().plot, plot(14));
}

#[test]
fn conquered_capital_relocates_and_retreats_to_first_tied_slot_even_if_occupied_by_a_builder() {
    let i = stock_rules().1;
    let (sim, (attacker, person, first)) = scenario(&[PlayerKind::Major; 2], |w| {
        leaders(w);
        found(w, A, 21);
        let city = found(w, B, 9);
        let lost = found(w, B, 18);
        found(w, B, 3);
        w.transfer_city(lost, A);
        let first = found(w, B, 15);
        w.edit_city(city, |c| c.hp = 1);
        w.set_war(A, B, true);
        spawn(w, B, i.builder, 15);
        (
            spawn(w, A, i.warrior, 8),
            spawn(w, B, i.great_general, 9),
            first,
        )
    });
    let mut sim = restore(&sim, A);
    attack(&mut sim, attacker, 9);
    assert_eq!(sim.state().players().get(B).unwrap().capital, first);
    assert_eq!(sim.state().units().get(person).unwrap().plot, plot(15));
}

#[test]
fn activation_and_income_keep_reused_city_order_after_reload() {
    let (r, i) = stock_rules();
    let (sim, (home, first, second)) = scenario(&[PlayerKind::Major; 2], |w| {
        leaders(w);
        let home = found(w, A, 5);
        let lost = found(w, A, 2);
        let second = found(w, A, 8);
        found(w, B, 21);
        w.transfer_city(lost, B);
        let first = found(w, A, 14);
        for city in [second, first] {
            w.edit_city(city, |c| {
                c.queue.push(ProductionOrder {
                    item: ProductionItem::Unit(i.warrior),
                    cost: 4000,
                    progress: 3999,
                    fraction: 0,
                })
            });
        }
        (home, first, second)
    });
    let mut sim = restore(&sim, B);
    let mut order = vec![];
    economy::treasury::research_with_cities(r, i, sim.state(), A, |city, _, _| order.push(city));
    assert_eq!(order, [home, first, second]);
    finish_recovery_round(&mut sim);
    let s = sim.state();
    assert_eq!(
        s.players()
            .get(A)
            .unwrap()
            .units
            .iter()
            .map(|&id| s.units().get(id).unwrap().plot)
            .collect::<Vec<_>>(),
        [plot(14), plot(8)]
    );
}

#[test]
fn transferred_traders_return_in_recycled_unit_order_to_the_first_tied_city() {
    use c6_sim::diplomacy::deals::Order::{Accept, Offer};
    use c6_state::diplomacy::{Payment, Terms};
    let i = stock_rules().1;
    let (mut sim, (gift, first, second)) = scenario(&[PlayerKind::Major; 2], |w| {
        leaders(w);
        w.set_met(A, B);
        found(w, A, 1);
        found(w, B, 22);
        let lost = found(w, A, 18);
        found(w, A, 6);
        let gift = found(w, A, 10);
        w.transfer_city(lost, B);
        found(w, A, 14);
        let removed = spawn(w, A, i.warrior, 1);
        let second = spawn(w, A, i.trader, 10);
        w.remove_unit(removed);
        let first = spawn(w, A, i.trader, 10);
        (gift, first, second)
    });
    sim.execute(
        A,
        Command::Deal(Offer {
            to: B,
            terms: Terms {
                give: Payment {
                    cities: vec![gift],
                    ..Default::default()
                },
                ..Default::default()
            },
        }),
    )
    .unwrap();
    let mut sim = restore(&sim, B);
    sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
    let s = sim.state();
    assert_eq!(s.cities().get(gift).unwrap().owner, B);
    for id in [first, second] {
        let u = s.units().get(id).unwrap();
        assert_eq!(u.plot, plot(14));
        assert!(u.movement.is_zero());
    }
    assert!(s.arrival_order(first) < s.arrival_order(second));
}
