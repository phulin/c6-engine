use super::*;
use crate::npc::homeland::Controllers;
use c6_core::UnitKind;
use c6_sim::state::ProductionOrder;
use values::with_city;

fn request(slot: usize) -> Request {
    Request {
        airstrike: None,
        slot,
        kind: UnitKind::Warrior,
        bid: 50000 * 256,
    }
}

#[test]
fn receive_uses_strict_original_bid_on_foundation_and_next_turn_only() {
    for elapsed in 0..=2 {
        with_city(
            |w, _, id| {
                let turn = w.state().turn();
                w.set_turn(turn + elapsed);
                w.set_city_founded_turn(id, turn);
                w.set_city_queue(
                    id,
                    vec![
                        ProductionOrder {
                            item: ProductionItem::Unit(UnitKind::Builder),
                            cost: 5000,
                            progress: 0,
                            fraction: 0
                        };
                        2
                    ],
                );
                w.set_city_production_overflow_stored(id, 3900);
            },
            |eval| {
                let v = eval.v;
                let city = eval.forecast.city().id;
                let r = request(0);
                let mut active = Contracts::default();
                active.remember_build(city, r.bid);
                active.receive(
                    v,
                    &Default::default(),
                    Source::Assault(r),
                    ProductionItem::Unit(r.kind),
                    r.bid,
                );
                assert_eq!(active.receipts[0].cities, [city]);
                assert_eq!(active.next_clear(v), None);
                active.receive(
                    v,
                    &Default::default(),
                    Source::Worker(city, PlotId::new(56)),
                    ProductionItem::Unit(UnitKind::Builder),
                    r.bid + 256,
                );
                assert!(active.receipts[1].cities.is_empty());
                active.remember_build(city, r.bid - 1);
                active.receive(
                    v,
                    &Default::default(),
                    Source::Assault(r),
                    ProductionItem::Unit(r.kind),
                    r.bid,
                );
                assert_eq!(active.next_clear(v), None);
                active.retire(Source::Assault(r));
                active.receive(
                    v,
                    &Default::default(),
                    Source::Assault(r),
                    ProductionItem::Unit(r.kind),
                    r.bid,
                );
                assert_eq!(
                    active.next_clear(v),
                    (elapsed <= 1).then_some(CityOrder::CancelProduction { city, index: 1 })
                );
            },
        );
    }
}

#[test]
fn equal_bids_keep_receipt_order_through_reissue_and_restore() {
    with_city(
        |w, _, city| {
            w.clear_city_queue(city);
            w.set_city_production_overflow_stored(city, 3900);
        },
        |eval| {
            let v = eval.v;
            let c = eval.forecast.city();
            let mut active = Contracts::default();
            let first = Source::Assault(request(8));
            let second = Source::Assault(request(1));
            let item = ProductionItem::Unit(request(1).kind);
            let bid = request(1).bid;
            for source in [first, second, first] {
                active.receive(v, &Default::default(), source, item, bid)
            }
            assert_eq!(active.receipts.len(), 2);
            let choose = |active: &mut Contracts| {
                let (i, value, k) = active
                    .choose_contract(v, c, eval, &BuildingBids::new(eval))
                    .unwrap();
                assert_eq!((value, k), (bid, item));
                active.receipts[i].source
            };
            assert_eq!(choose(&mut active), first);
            active.retire(first);
            active.receive(v, &Default::default(), first, item, bid);
            let mut copy = bincode::deserialize(&bincode::serialize(&active).unwrap()).unwrap();
            assert_eq!(choose(&mut copy), second);
            assert_eq!(choose(&mut active), second);
            assert_eq!(active, copy);
            active.begin(v, c.id, 0);
            assert!(active.working(1, request(1).kind));
            assert_eq!(choose(&mut active), first);
        },
    );
}

#[test]
fn new_city_event_uses_vacated_tree_slot_without_reordering_live_handles() {
    let a = CityId::new(1);
    let b = CityId::new(2);
    let mut manager = Controllers::default();
    let initial = [Event::Order(a), Event::Worker(a), Event::Order(b)];
    manager.start_events(&initial);
    assert_eq!(manager.event_order().collect::<Vec<_>>(), initial);
    manager.finish_events(&initial[1..]);
    assert_eq!(manager.event_order().collect::<Vec<_>>(), initial[1..]);
    let mut copy: Controllers =
        bincode::deserialize(&bincode::serialize(&manager).unwrap()).unwrap();
    for m in [&mut manager, &mut copy] {
        m.start_events(&[initial[1], initial[2], Event::Worker(b)]);
        assert_eq!(
            m.event_order().collect::<Vec<_>>(),
            [Event::Worker(b), initial[1], initial[2]]
        );
    }
    assert_eq!(copy, manager);
}

#[test]
fn economic_keeps_old_worker_before_newer_city_orders_after_reprioritizing_operations() {
    use activation::Purchase;
    let first = CityId::new(1);
    let second = CityId::new(2);
    let plot = PlotId::new(6);
    let worker = Source::Worker(second, plot);
    let old = request(7);
    let new = request(1);
    let mut seat = MinorSeat::default();
    for source in [
        worker,
        Source::Assault(old),
        Source::Order(first),
        Source::Assault(new),
        Source::Order(second),
    ] {
        seat.development.receipts.push(Receipt {
            source,
            item: ProductionItem::Unit(match source {
                Source::Worker(..) => UnitKind::Builder,
                _ => old.kind,
            }),
            value: old.bid,
            cities: vec![first, second],
            working: None,
            after: None,
        });
    }
    let mut pending = seat.purchases();
    assert_eq!(pending.pop(), Some(Purchase::Reinforcement(old)));
    assert_eq!(pending.pop(), Some(Purchase::Reinforcement(new)));
    assert_eq!(pending.pop(), Some(Purchase::Worker(second, plot)));
    assert_eq!(pending.pop(), Some(Purchase::City(first)));
    assert_eq!(pending.pop(), Some(Purchase::City(second)));
    assert!(pending.is_empty());
    seat.development.receipts[0].working = Some(first);
    assert_eq!(seat.development.worker_origin(second), Some(first));
    assert!(!seat.purchases().contains(&Purchase::Worker(second, plot)));
}

#[test]
fn interrupted_clear_does_not_remove_a_replacement_order() {
    let unit = ProductionItem::Unit(UnitKind::Builder);
    with_city(
        |w, _, city| {
            w.set_city_queue(
                city,
                vec![
                    ProductionOrder {
                        item: unit,
                        progress: 0,
                        fraction: 0,
                        cost: 5000
                    };
                    2
                ],
            );
        },
        |eval| {
            let city = eval.forecast.city().id;
            let mut active = Contracts::default();
            active.clear.push((city, vec![unit, unit]));
            assert_eq!(
                active.next_clear(eval.v),
                Some(CityOrder::CancelProduction { city, index: 1 })
            );
            let mut copy: Contracts =
                bincode::deserialize(&bincode::serialize(&active).unwrap()).unwrap();
            assert_eq!(copy.next_clear(eval.v), None);
            assert!(copy.clear.is_empty());
        },
    );
}

#[test]
fn completed_order_keeps_its_handle_until_the_city_event_sweep() {
    with_city(
        |w, _, id| w.clear_city_queue(id),
        |eval| {
            let v = eval.v;
            let city = eval.forecast.city();
            let mut manager = Controllers::default();
            manager.sync_cities(v);
            manager.start_events(&[Event::Order(city.id)]);
            let mut orders = Contracts::default();
            v.preview_decision(|rng| {
                let buildings = BuildingBids::new(eval);
                orders.plan_city(v, city, eval, &buildings, rng, &manager);
                assert!(orders.orders.is_empty());
                manager.finish_events(&[]);
                orders.plan_city(v, city, eval, &buildings, rng, &manager);
                assert_eq!(orders.orders.len(), 1);
                c6_sim::Command::EndTurn
            })
            .unwrap();
        },
    );
}

#[test]
fn simultaneous_worker_and_district_triggers_compete_in_controller_order() {
    with_city(
        |_, _, _| {},
        |eval| {
            let city = eval.forecast.city().id;
            let v = eval.v;
            let mut active = Contracts::default();
            active.reserve_worker(v, &eval.military, city, None, true);
            let (plot, worker) = active.reservation(v, city).unwrap();
            let district = Event::District(city);
            let improvement = Event::Worker(city);
            for (first, delta, holds, worker_wins) in [
                (district, -21, Some(Reservation::Displaced), true),
                (district, -20, Some(Reservation::Held), false),
                (improvement, 20, None, true),
                (improvement, 21, Some(Reservation::Held), false),
            ] {
                let mut goals = active.clone();
                goals.districts.push(DistrictGoal {
                    city,
                    kind: c6_core::DistrictKind::Campus,
                    plot,
                    value: worker + delta * 256,
                    reservation: Reservation::Pending,
                    stage: Stage::Unlock,
                    waited: 0,
                });
                goals.claim_site(v, first);
                let mut restored: Contracts =
                    bincode::deserialize(&bincode::serialize(&goals).unwrap()).unwrap();
                restored.claim_site(
                    v,
                    if first == district {
                        improvement
                    } else {
                        district
                    },
                );
                assert_eq!(restored, goals);
                assert_eq!(goals.districts.first().map(|g| g.reservation), holds);
                assert_eq!(goals.reservation(v, city).is_some(), worker_wins);
            }
        },
    );
}
